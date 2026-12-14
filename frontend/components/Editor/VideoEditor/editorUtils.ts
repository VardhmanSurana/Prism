import type { VideoClipAnalysis } from '@/types/nle';
import { apiClient } from '@/services/apiClient';
import { pollProxyJob } from '@/services/videoProxy';
import { useNLEStore } from '@/store/nleStore';

/**
 * formatTimecode - Formats format timecode.
 */
export function formatTimecode(seconds: number, fps: number = 30): string {
  const m = Math.floor(seconds / 60);
  const s = Math.floor(seconds % 60);
  const f = Math.floor((seconds % 1) * fps);
  return `${m}:${String(s).padStart(2, '0')}:${String(f).padStart(2, '0')}`;
}

/**
 * recoverMissingProxies - Re-probes unique spine video sources that have no
 * proxy yet (saved before proxy completion, or opened in a new session) and
 * attaches/polls the backend proxy encode in the background.
 */
export async function recoverMissingProxies(): Promise<void> {
  const state = useNLEStore.getState();
  const missingPaths = new Set<string>();
  for (const clip of state.spine) {
    if (clip.mediaType === 'video' && !clip.proxyPath && clip.sourcePath) {
      missingPaths.add(clip.sourcePath);
    }
  }
  if (missingPaths.size === 0) return;

  const attach = (sourcePath: string, proxyPath: string) => {
    const latest = useNLEStore.getState();
    const targets = [...latest.spine, ...latest.audio].filter(
      (c) => c.sourcePath === sourcePath && !c.proxyPath,
    );
    for (const clip of targets) latest.setClipProxyPath(clip.id, proxyPath);
  };

  for (const sourcePath of missingPaths) {
    try {
      const analysis = await apiClient.post<VideoClipAnalysis>('/api/v1/nle/clips/analyze', {
        source_path: sourcePath,
      });
      if (analysis.proxy_path) {
        attach(analysis.source_path || sourcePath, analysis.proxy_path);
      } else if (analysis.job_id) {
        const jobId = analysis.job_id;
        pollProxyJob(jobId, ({ proxyPath, error }) => {
          if (proxyPath) attach(sourcePath, proxyPath);
          else if (error) console.warn('[NLE] Proxy recovery failed:', error);
        });
      }
    } catch (err) {
      console.warn('[NLE] Proxy recovery probe failed:', err);
    }
  }
}
