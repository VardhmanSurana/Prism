/**
 * Client for the backend's async browser-proxy encode jobs.
 *
 * The backend turns sources a browser cannot decode (HEVC, 10-bit H.264,
 * AC-3 audio, exotic containers) into an H.264/AAC MP4 with `+faststart`,
 * served over the Range-capable `/api/v1/nle/stream` route. `analyze` starts
 * the encode eagerly and returns a `job_id`; this helper polls it to
 * completion so callers can attach `clip.proxyPath` when it becomes ready.
 */

import { API_BASE } from '@/constants';

const POLL_INTERVAL_MS = 2000;
/** A long 4K clip can take minutes on CPU; the budget is generous but finite. */
const POLL_TIMEOUT_MS = 15 * 60 * 1000;

export interface ProxyJobSettlement {
  proxyPath: string | null;
  error?: string;
}

interface ProxyJobStatus {
  status?: string;
  proxy_path?: string | null;
  error?: string | null;
}

/**
 * Polls a proxy job until it settles, then invokes `onSettled` exactly once.
 * @param jobId - Job id returned by `/api/v1/nle/clips/proxy` or `analyze`.
 * @param onSettled - Called with the proxy path on success, or an error.
 * @returns Cancel function; call it when the owning component unmounts.
 */
export function pollProxyJob(
  jobId: string,
  onSettled: (result: ProxyJobSettlement) => void,
): () => void {
  const startedAt = Date.now();
  let settled = false;

  const finish = (result: ProxyJobSettlement) => {
    if (settled) return;
    settled = true;
    clearInterval(timer);
    onSettled(result);
  };

  const timer = setInterval(async () => {
    try {
      const res = await fetch(`${API_BASE}/api/v1/nle/clips/proxy/${jobId}`);
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const job: ProxyJobStatus = await res.json();

      if (job.status === 'ready' && job.proxy_path) {
        finish({ proxyPath: job.proxy_path });
      } else if (job.status === 'error' || job.status === 'not_found') {
        finish({ proxyPath: null, error: job.error ?? job.status });
      } else if (Date.now() - startedAt > POLL_TIMEOUT_MS) {
        finish({ proxyPath: null, error: 'proxy encode timed out' });
      }
    } catch (e) {
      finish({ proxyPath: null, error: String(e) });
    }
  }, POLL_INTERVAL_MS);

  return () => {
    // Cancel silently: the owner is unmounting, so there is nobody to notify.
    settled = true;
    clearInterval(timer);
  };
}
