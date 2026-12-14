/**
 * ExportDialog — Backend FFmpeg export (async job API).
 *
 * POST /api/v1/nle/export -> poll GET /api/v1/nle/export/:job_id ->
 * GET /api/v1/nle/export/:job_id/download. Web downloads via blob link;
 * Tauri saves via the native save dialog + fs write.
 */
import React, { useState, useCallback, useEffect, useRef } from 'react';
import { useNLEStore } from '@/store/nleStore';
import { API_BASE, withMediaToken } from '@/constants';
import { apiClient } from '@/services/apiClient';
import { usePlatform } from '@/hooks/usePlatform';
import { useTelemetry } from '@/hooks/useTelemetry';
import type { ExportJobStatusResponse } from '@/types/nle';
import { X, Download, Check, Loader2 } from 'lucide-react';

interface ExportDialogProps {
  onClose: () => void;
}

const EXPORT_PRESETS = [
  { name: 'YouTube 1080p', w: 1920, h: 1080, fps: 30, quality: 'high' as const },
  { name: 'YouTube 4K', w: 3840, h: 2160, fps: 30, quality: 'high' as const },
  { name: 'Instagram Reel', w: 1080, h: 1920, fps: 30, quality: 'high' as const },
  { name: 'TikTok', w: 1080, h: 1920, fps: 30, quality: 'high' as const },
  { name: 'Twitter', w: 1280, h: 720, fps: 30, quality: 'medium' as const },
] as const;

type Quality = 'low' | 'medium' | 'high';

/**
 * ExportDialog - Renders export dialog.
 */
export const ExportDialog: React.FC<ExportDialogProps> = ({ onClose }) => {
  const toProjectJson = useNLEStore((s) => s.toProjectJson);
  const projectId = useNLEStore((s) => s.projectId);
  const projectName = useNLEStore((s) => s.projectName);
  const projectWidth = useNLEStore((s) => s.projectWidth);
  const projectHeight = useNLEStore((s) => s.projectHeight);
  const projectFps = useNLEStore((s) => s.projectFps);
  const spineLength = useNLEStore((s) => s.spine.length);
  const { isTauri } = usePlatform();
  const { logAction, logError } = useTelemetry();

  const [resolution, setResolution] = useState<[number, number]>([projectWidth, projectHeight]);
  const [fps, setFps] = useState(projectFps);
  const [quality, setQuality] = useState<Quality>('high');
  const [activePreset, setActivePreset] = useState<string>('YouTube 1080p');
  const [isExporting, setIsExporting] = useState(false);
  const [stage, setStage] = useState<string | null>(null);
  const [progressPercent, setProgressPercent] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [downloadUrl, setDownloadUrl] = useState<string | null>(null);
  const [savedPath, setSavedPath] = useState<string | null>(null);
  const jobIdRef = useRef<string | null>(null);
  const cancelledRef = useRef(false);

  useEffect(() => {
    return () => {
      cancelledRef.current = true;
      if (downloadUrl) URL.revokeObjectURL(downloadUrl);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const applyPreset = (preset: (typeof EXPORT_PRESETS)[number]) => {
    setActivePreset(preset.name);
    setResolution([preset.w, preset.h]);
    setFps(preset.fps);
    setQuality(preset.quality);
  };

  const downloadReadyFile = useCallback(
    async (jobId: string) => {
      const url = withMediaToken(`${API_BASE}/api/v1/nle/export/${jobId}/download`);
      const res = await fetch(url);
      if (!res.ok) throw new Error(`Download failed (${res.status})`);
      const blob = await res.blob();
      const safeName =
        (projectName || 'prism_export').replace(/[^\w\- ]+/g, '').trim() || 'prism_export';

      if (isTauri) {
        const { save } = await import('@tauri-apps/plugin-dialog');
        const targetPath = await save({
          defaultPath: `${safeName}.mp4`,
          filters: [{ name: 'Video', extensions: ['mp4'] }],
        });
        if (!targetPath) return;
        const { writeFile } = await import('@tauri-apps/plugin-fs');
        await writeFile(targetPath, new Uint8Array(await blob.arrayBuffer()));
        setSavedPath(targetPath);
      } else {
        const objectUrl = URL.createObjectURL(blob);
        setDownloadUrl((prev) => {
          if (prev) URL.revokeObjectURL(prev);
          return objectUrl;
        });
        const anchor = document.createElement('a');
        anchor.href = objectUrl;
        anchor.download = `${safeName}.mp4`;
        document.body.appendChild(anchor);
        anchor.click();
        anchor.remove();
      }
    },
    [isTauri, projectName],
  );

  const pollJob = useCallback(
    async (jobId: string) => {
      for (;;) {
        if (cancelledRef.current) return;
        await new Promise((resolve) => setTimeout(resolve, 1500));
        if (cancelledRef.current) return;
        const job = await apiClient.get<ExportJobStatusResponse>(`/api/v1/nle/export/${jobId}`);
        if (cancelledRef.current) return;
        setStage(job.stage ?? null);
        setProgressPercent(Math.round(job.progress ?? 0));
        if (job.status === 'ready') {
          await downloadReadyFile(jobId);
          logAction('VideoEditor', 'export_complete', { jobId, resolution, fps, quality });
          return;
        }
        if (job.status === 'error' || job.status === 'cancelled' || job.status === 'not_found') {
          throw new Error(job.error || `Export ${job.status}`);
        }
      }
    },
    [downloadReadyFile, logAction, resolution, fps, quality],
  );

  const handleExport = useCallback(async () => {
    cancelledRef.current = false;
    setIsExporting(true);
    setError(null);
    setSavedPath(null);
    setStage('Queued');
    setProgressPercent(0);
    logAction('VideoEditor', 'export_start', { resolution, fps, quality });

    try {
      const job = await apiClient.post<ExportJobStatusResponse>('/api/v1/nle/export', {
        ...(projectId ? { project_id: projectId } : {}),
        project_json: toProjectJson(),
        resolution,
        fps,
        quality,
      });
      if (!job.job_id) throw new Error('Export job was not created');
      jobIdRef.current = job.job_id;
      await pollJob(job.job_id);
    } catch (e) {
      if (!cancelledRef.current) {
        const message = e instanceof Error ? e.message : 'Export failed';
        setError(message);
        logError('VideoEditor', 'export_failed', message);
      }
    } finally {
      if (!cancelledRef.current) setIsExporting(false);
    }
  }, [projectId, toProjectJson, resolution, fps, quality, pollJob, logAction, logError]);

  const handleCancel = useCallback(async () => {
    cancelledRef.current = true;
    const jobId = jobIdRef.current;
    if (jobId) {
      try {
        await apiClient.delete(`/api/v1/nle/export/${jobId}`);
      } catch {
        // Job may already have finished; local cancel still applies.
      }
    }
    setIsExporting(false);
    setStage('Cancelled');
  }, []);

  const isDone = !isExporting && (downloadUrl !== null || savedPath !== null);
  const hasFailed = !isExporting && error !== null;

  const optionButton = (active: boolean) =>
    `px-2.5 py-1.5 text-[11px] rounded-lg border transition-colors cursor-pointer ${
      active
        ? 'bg-[#e5a93c] text-[#151312] border-[#e5a93c] font-semibold shadow-sm'
        : 'bg-white/[0.04] text-zinc-300 border-white/10 hover:border-white/25 hover:text-white'
    }`;

  return (
    <div
      className="fixed inset-0 z-[120] bg-black/70 flex items-center justify-center p-4"
      onClick={onClose}
    >
      <div
        className="w-full max-w-md bg-[#1d1b1a] border border-white/10 rounded-2xl shadow-2xl select-none"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="h-12 flex items-center justify-between px-4 border-b border-white/10">
          <span className="text-[#f5f0ed] text-sm font-semibold">Export video</span>
          <button
            onClick={onClose}
            className="text-zinc-400 hover:text-white p-1.5 rounded-lg hover:bg-white/5 transition-colors cursor-pointer"
            title="Close"
          >
            <X size={16} />
          </button>
        </div>

        <div className="p-4 space-y-4 max-h-[70vh] overflow-y-auto">
          <div>
            <span className="text-zinc-400 text-[10px] font-medium block mb-1.5 uppercase tracking-wider">
              Preset
            </span>
            <div className="flex flex-wrap gap-1.5">
              {EXPORT_PRESETS.map((preset) => (
                <button
                  key={preset.name}
                  onClick={() => applyPreset(preset)}
                  className={optionButton(activePreset === preset.name)}
                >
                  {preset.name}
                </button>
              ))}
              <button
                onClick={() => setActivePreset('Custom')}
                className={optionButton(activePreset === 'Custom')}
              >
                Custom
              </button>
            </div>
          </div>

          <div>
            <span className="text-zinc-400 text-[10px] font-medium block mb-1.5 uppercase tracking-wider">
              Resolution
            </span>
            <div className="flex flex-wrap gap-1.5">
              {(
                [
                  [1280, 720],
                  [1920, 1080],
                  [3840, 2160],
                  [1080, 1920],
                  [1080, 1080],
                ] as [number, number][]
              ).map(([w, h]) => (
                <button
                  key={`${w}x${h}`}
                  onClick={() => {
                    setActivePreset('Custom');
                    setResolution([w, h]);
                  }}
                  className={optionButton(resolution[0] === w && resolution[1] === h)}
                >
                  {w}×{h}
                </button>
              ))}
            </div>
          </div>

          <div className="grid grid-cols-2 gap-3">
            <div>
              <span className="text-zinc-400 text-[10px] font-medium block mb-1.5 uppercase tracking-wider">
                Frame rate
              </span>
              <div className="flex gap-1.5">
                {[24, 30, 60].map((value) => (
                  <button
                    key={value}
                    onClick={() => setFps(value)}
                    className={optionButton(fps === value)}
                  >
                    {value}
                  </button>
                ))}
              </div>
            </div>
            <div>
              <span className="text-zinc-400 text-[10px] font-medium block mb-1.5 uppercase tracking-wider">
                Quality
              </span>
              <div className="flex gap-1.5">
                {(['low', 'medium', 'high'] as Quality[]).map((value) => (
                  <button
                    key={value}
                    onClick={() => setQuality(value)}
                    className={`${optionButton(quality === value)} capitalize`}
                  >
                    {value}
                  </button>
                ))}
              </div>
            </div>
          </div>

          {spineLength === 0 && (
            <p className="text-amber-400/90 text-[11px] leading-relaxed">
              Add at least one clip to the video spine before exporting.
            </p>
          )}

          {(isExporting || stage) && (
            <div className="space-y-1.5">
              <div className="flex items-center justify-between text-[11px]">
                <span className="text-zinc-300 flex items-center gap-1.5">
                  {isExporting && <Loader2 size={12} className="animate-spin text-[#e5a93c]" />}
                  {isDone && <Check size={12} className="text-emerald-400" />}
                  {stage ?? 'Working…'}
                </span>
                <span className="text-zinc-500 font-mono tabular-nums">{progressPercent}%</span>
              </div>
              <div className="h-1.5 rounded-full bg-white/10 overflow-hidden">
                <div
                  className={`h-full transition-all duration-300 ${hasFailed ? 'bg-red-400' : isDone ? 'bg-emerald-400' : 'bg-[#e5a93c]'}`}
                  style={{
                    width: `${Math.min(100, Math.max(isExporting ? 2 : 0, progressPercent))}%`,
                  }}
                />
              </div>
            </div>
          )}

          {error && (
            <p className="text-red-300 text-[11px] leading-relaxed border border-red-400/30 bg-red-400/5 rounded-lg p-2.5">
              {error}
            </p>
          )}

          {savedPath && (
            <p className="text-emerald-300 text-[11px] leading-relaxed border border-emerald-400/30 bg-emerald-400/5 rounded-lg p-2.5 break-all">
              Saved to {savedPath}
            </p>
          )}

          {downloadUrl && (
            <a
              href={downloadUrl}
              download={`${(projectName || 'prism_export').replace(/[^\w\- ]+/g, '').trim() || 'prism_export'}.mp4`}
              className="flex items-center justify-center gap-1.5 text-[#e5a93c] hover:text-[#f0c26a] text-[11px] font-medium transition-colors"
            >
              <Download size={13} />
              Download again
            </a>
          )}
        </div>

        <div className="h-14 flex items-center justify-end gap-2 px-4 border-t border-white/10">
          {isExporting ? (
            <button
              onClick={() => void handleCancel()}
              className="px-3.5 py-1.5 rounded-lg border border-white/15 text-zinc-300 text-[11px] font-medium hover:border-red-400/40 hover:text-red-400 transition-colors cursor-pointer"
            >
              Cancel export
            </button>
          ) : (
            <button
              onClick={onClose}
              className="px-3.5 py-1.5 rounded-lg border border-white/15 text-zinc-300 text-[11px] font-medium hover:bg-white/5 transition-colors cursor-pointer"
            >
              Close
            </button>
          )}
          <button
            onClick={() => void handleExport()}
            disabled={isExporting || spineLength === 0}
            className="flex items-center gap-1.5 bg-[#e5a93c] hover:bg-[#d4982f] disabled:opacity-40 disabled:cursor-not-allowed text-[#151312] text-[11px] font-bold px-3.5 py-1.5 rounded-lg transition-all shadow-md shadow-[#e5a93c]/20 cursor-pointer"
          >
            <Download size={13} strokeWidth={2.5} />
            {isExporting ? 'Exporting…' : 'Export MP4'}
          </button>
        </div>
      </div>
    </div>
  );
};

export default ExportDialog;
