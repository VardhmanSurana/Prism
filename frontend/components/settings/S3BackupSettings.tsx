import React, { useEffect, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  Cloud,
  ExternalLink,
  Play,
  RefreshCw,
} from 'lucide-react';
import { API_BASE } from '../../constants';
import { RestoreBackupCard } from './RestoreBackupCard';

interface BackupStatus {
  pending: number;
  uploaded: number;
  failed: number;
  skipped: number;
  bytes_uploaded: number;
  last_error: string | null;
}

interface S3BackupState {
  enabled: boolean;
  endpoint: string;
  region: string;
  bucket: string;
  access_key_id: string;
  has_secret: boolean;
  prefix: string;
  path_style: boolean;
  max_upload_mb: number;
  part_size_bytes: number;
  include_videos: boolean;
  status: BackupStatus;
}

const EMPTY_STATUS: BackupStatus = {
  pending: 0,
  uploaded: 0,
  failed: 0,
  skipped: 0,
  bytes_uploaded: 0,
  last_error: null,
};

const api = (path: string) => `${API_BASE}/api/v1${path}`;

const formatBytes = (bytes: number): string => {
  if (!bytes) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  const power = Math.min(units.length - 1, Math.floor(Math.log(bytes) / Math.log(1024)));
  const value = bytes / 1024 ** power;
  return `${value >= 10 || power === 0 ? value.toFixed(0) : value.toFixed(1)} ${units[power]}`;
};

const errorText = async (res: Response): Promise<string> => {
  const text = (await res.text()).trim();
  return text || `Request failed (HTTP ${res.status})`;
};

async function fetchState(): Promise<S3BackupState> {
  const res = await fetch(api('/backups/s3'));
  if (!res.ok) throw new Error(await errorText(res));
  return res.json();
}

const fieldClass =
  'w-full rounded-xl border border-white/5 bg-[#1a1817] px-3 py-2 text-xs text-[#e7e1df] placeholder:text-[#78716c] focus:border-white/15 focus:outline-none';

/**
 * S3BackupSettings - opt-in offsite copy to any S3-compatible store (Amazon
 * S3, Backblaze B2, Cloudflare R2, MinIO, ...). Parts are stored under
 * <prefix>/<sha prefix>/<sha256>_pN so a restore can rebuild a file from the
 * key alone. Nothing runs until the toggle is on.
 */
export const S3BackupSettings: React.FC = () => {
  const [loaded, setLoaded] = useState(false);
  const [enabled, setEnabled] = useState(false);
  const [endpoint, setEndpoint] = useState('');
  const [region, setRegion] = useState('us-east-1');
  const [bucket, setBucket] = useState('');
  const [accessKeyId, setAccessKeyId] = useState('');
  const [secretKey, setSecretKey] = useState('');
  const [hasSecret, setHasSecret] = useState(false);
  const [prefix, setPrefix] = useState('prism-parts');
  const [pathStyle, setPathStyle] = useState(true);
  const [maxUploadMb, setMaxUploadMb] = useState(100);
  const [includeVideos, setIncludeVideos] = useState(true);
  const [status, setStatus] = useState<BackupStatus>(EMPTY_STATUS);
  const [busy, setBusy] = useState<'save' | 'test' | 'run' | 'retry' | null>(null);
  const [message, setMessage] = useState<{ tone: 'ok' | 'warn'; text: string } | null>(null);

  const apply = (state: S3BackupState) => {
    setEnabled(state.enabled);
    setEndpoint(state.endpoint ?? '');
    setRegion(state.region ?? 'us-east-1');
    setBucket(state.bucket ?? '');
    setAccessKeyId(state.access_key_id ?? '');
    setHasSecret(state.has_secret);
    setPrefix(state.prefix ?? 'prism-parts');
    setPathStyle(state.path_style ?? true);
    setMaxUploadMb(state.max_upload_mb);
    setIncludeVideos(state.include_videos);
    setStatus(state.status ?? EMPTY_STATUS);
  };

  useEffect(() => {
    let cancelled = false;
    fetchState()
      .then((state) => {
        if (!cancelled) apply(state);
      })
      .catch((err: unknown) =>
        setMessage({
          tone: 'warn',
          text: err instanceof Error ? err.message : 'Could not load S3 settings.',
        })
      )
      .finally(() => {
        if (!cancelled) setLoaded(true);
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const send = async (
    kind: 'save' | 'test' | 'run' | 'retry',
    path: string,
    init: RequestInit
  ): Promise<Record<string, unknown> | null> => {
    setBusy(kind);
    setMessage(null);
    try {
      const res = await fetch(api(path), init);
      if (!res.ok) throw new Error(await errorText(res));
      return (await res.json()) as Record<string, unknown>;
    } catch (err) {
      setMessage({ tone: 'warn', text: err instanceof Error ? err.message : 'Request failed.' });
      return null;
    } finally {
      setBusy(null);
    }
  };

  const save = async (overrides: Record<string, unknown> = {}) => {
    const result = await send('save', '/backups/s3', {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        enabled,
        endpoint: endpoint.trim(),
        region: region.trim() || 'us-east-1',
        bucket: bucket.trim(),
        access_key_id: accessKeyId.trim(),
        secret_access_key: secretKey.trim() ? secretKey.trim() : null,
        prefix: prefix.trim() || 'prism-parts',
        path_style: pathStyle,
        max_upload_mb: maxUploadMb,
        include_videos: includeVideos,
        ...overrides,
      }),
    });
    if (!result) return false;
    apply(result as unknown as S3BackupState);
    setSecretKey('');
    setMessage({ tone: 'ok', text: 'S3 settings saved.' });
    return true;
  };

  const toggle = async (next: boolean) => {
    const previous = enabled;
    setEnabled(next);
    if (!(await save({ enabled: next }))) setEnabled(previous);
  };

  const test = async () => {
    const result = await send('test', '/backups/s3/test', { method: 'POST' });
    if (!result) return;
    setMessage({
      tone: result.ok ? 'ok' : 'warn',
      text: result.ok
        ? 'The bucket accepted a write, read and delete.'
        : 'The bucket answered but the test object did not read back intact.',
    });
  };

  const runNow = async () => {
    const result = await send('run', '/backups/s3/run', { method: 'POST' });
    if (!result) return;
    setMessage({
      tone: 'ok',
      text: `Queued ${result.queued as number} part(s) from ${result.scanned as number} item(s). Uploading continues in the background.`,
    });
  };

  const retryFailed = async () => {
    const result = await send('retry', '/backups/s3/retry', { method: 'POST' });
    if (!result) return;
    setMessage({ tone: 'ok', text: `Retrying ${result.retried as number} failed part(s).` });
  };

  if (!loaded) {
    return <p className="text-xs text-[#a8a29e]">Loading S3 settings…</p>;
  }

  return (
    <div className="space-y-6">
      <div className="rounded-2xl border border-white/5 bg-[#211f1e] p-5">
        <div className="flex items-start justify-between gap-4">
          <div className="min-w-0">
            <div className="mb-1 flex items-center gap-2">
              <Cloud size={15} className="text-[#a8a29e]" />
              <h3 className="font-serif text-lg text-[#f5f0ed]">S3 offsite backup</h3>
            </div>
            <p className="text-xs text-[#a8a29e]">
              A second copy of your originals in any S3-compatible bucket (Amazon S3, Backblaze B2,
              Cloudflare R2, MinIO). Parts are written under{' '}
              <code className="text-[#d6d3d1]">prism-parts/</code> named by content hash, so a
              restore can rebuild each file without an index. Off by default.
            </p>
          </div>
          <button
            type="button"
            role="switch"
            aria-checked={enabled}
            aria-label="Enable S3 backup"
            disabled={busy === 'save'}
            onClick={() => void toggle(!enabled)}
            className={`relative mt-1 h-6 w-11 shrink-0 rounded-full border transition-colors disabled:opacity-50 ${
              enabled ? 'border-emerald-400/40 bg-emerald-500/70' : 'border-white/10 bg-[#2c2928]'
            }`}
          >
            <span
              className={`absolute top-0.5 rounded-full bg-[#f5f0ed] transition-all ${
                enabled ? 'left-[22px]' : 'left-0.5'
              }`}
              style={{ width: 18, height: 18 }}
            />
          </button>
        </div>
        <div className="mt-3 text-[11px] text-[#78716c]">
          {enabled ? 'Backup is enabled.' : 'Backup is off. Imports will not be uploaded.'}
        </div>
      </div>

      <div className="rounded-2xl border border-white/5 bg-[#211f1e] p-5">
        <h3 className="mb-1 font-serif text-lg text-[#f5f0ed]">Bucket</h3>
        <p className="mb-4 text-xs text-[#a8a29e]">
          The secret access key is stored in Prism&apos;s encrypted vault and is never shown again.
          Path-style addressing works on B2, R2 and MinIO; turn it off for a virtual-host-only
          endpoint.
        </p>
        <div className="grid gap-4 sm:grid-cols-2">
          <label className="flex flex-col gap-1.5 sm:col-span-2">
            <span className="text-xs font-medium text-[#f5f0ed]">Endpoint URL</span>
            <input
              type="url"
              value={endpoint}
              onChange={(e) => setEndpoint(e.target.value)}
              placeholder="https://s3.us-east-005.backblazeb2.com"
              className={fieldClass}
            />
          </label>
          <label className="flex flex-col gap-1.5">
            <span className="text-xs font-medium text-[#f5f0ed]">Region</span>
            <input
              type="text"
              value={region}
              onChange={(e) => setRegion(e.target.value)}
              placeholder="us-east-1"
              className={fieldClass}
            />
          </label>
          <label className="flex flex-col gap-1.5">
            <span className="text-xs font-medium text-[#f5f0ed]">Bucket</span>
            <input
              type="text"
              value={bucket}
              onChange={(e) => setBucket(e.target.value)}
              placeholder="prism-backups"
              className={fieldClass}
            />
          </label>
          <label className="flex flex-col gap-1.5">
            <span className="text-xs font-medium text-[#f5f0ed]">Access key ID</span>
            <input
              type="text"
              autoComplete="username"
              value={accessKeyId}
              onChange={(e) => setAccessKeyId(e.target.value)}
              className={fieldClass}
            />
          </label>
          <label className="flex flex-col gap-1.5">
            <span className="text-xs font-medium text-[#f5f0ed]">Secret access key</span>
            <input
              type="password"
              autoComplete="new-password"
              value={secretKey}
              onChange={(e) => setSecretKey(e.target.value)}
              placeholder={hasSecret ? '•••••••• saved' : ''}
              className={fieldClass}
            />
          </label>
          <label className="flex flex-col gap-1.5">
            <span className="text-xs font-medium text-[#f5f0ed]">Key prefix</span>
            <input
              type="text"
              value={prefix}
              onChange={(e) => setPrefix(e.target.value)}
              placeholder="prism-parts"
              className={fieldClass}
            />
          </label>
          <label className="flex flex-col gap-1.5">
            <span className="text-xs font-medium text-[#f5f0ed]">Max part size (MB, up to 1024)</span>
            <input
              type="number"
              min={1}
              max={1024}
              value={maxUploadMb}
              onChange={(e) => setMaxUploadMb(Math.max(1, Math.min(1024, Number(e.target.value) || 1)))}
              className={fieldClass}
            />
          </label>
          <label className="flex items-center gap-2 pt-6 text-xs text-[#d6d3d1]">
            <input
              type="checkbox"
              checked={pathStyle}
              onChange={(e) => setPathStyle(e.target.checked)}
              className="h-4 w-4 accent-emerald-500"
            />
            Path-style addressing
          </label>
          <label className="flex items-center gap-2 pt-6 text-xs text-[#d6d3d1]">
            <input
              type="checkbox"
              checked={includeVideos}
              onChange={(e) => setIncludeVideos(e.target.checked)}
              className="h-4 w-4 accent-emerald-500"
            />
            Include videos
          </label>
        </div>

        <div className="mt-4 flex flex-wrap gap-2">
          <button
            type="button"
            disabled={busy !== null}
            onClick={() => void save()}
            className="rounded-full border border-white/10 px-3 py-1.5 text-xs text-[#d6d3d1] transition-colors hover:bg-[#2c2928] disabled:cursor-not-allowed disabled:opacity-40"
          >
            {busy === 'save' ? 'Saving…' : 'Save settings'}
          </button>
          <button
            type="button"
            disabled={busy !== null || !endpoint.trim() || !bucket.trim()}
            onClick={() => void test()}
            className="rounded-full border border-white/10 px-3 py-1.5 text-xs text-[#d6d3d1] transition-colors hover:bg-[#2c2928] disabled:cursor-not-allowed disabled:opacity-40"
          >
            {busy === 'test' ? 'Testing…' : 'Test connection'}
          </button>
        </div>

        {message && (
          <p
            role="status"
            className={`mt-3 flex items-start gap-1.5 text-xs ${
              message.tone === 'ok' ? 'text-emerald-300' : 'text-amber-300'
            }`}
          >
            {message.tone === 'ok' ? (
              <CheckCircle2 size={13} className="mt-0.5 shrink-0" />
            ) : (
              <AlertTriangle size={13} className="mt-0.5 shrink-0" />
            )}
            <span>{message.text}</span>
          </p>
        )}
      </div>

      <div className="rounded-2xl border border-white/5 bg-[#211f1e] p-5">
        <h3 className="mb-3 font-serif text-lg text-[#f5f0ed]">Queue</h3>
        <div className="grid grid-cols-2 gap-3 sm:grid-cols-4">
          {[
            { label: 'Pending', value: status.pending },
            { label: 'Uploaded', value: status.uploaded },
            { label: 'Failed', value: status.failed },
            { label: 'Uploaded size', value: formatBytes(status.bytes_uploaded) },
          ].map((entry) => (
            <div key={entry.label} className="rounded-xl border border-white/5 bg-[#1a1817] p-3">
              <div className="text-[10px] uppercase tracking-wider text-[#78716c]">{entry.label}</div>
              <div className="mt-1 font-mono text-sm text-[#f5f0ed]">{entry.value}</div>
            </div>
          ))}
        </div>
        {status.last_error && (
          <p className="mt-3 flex items-start gap-1.5 text-xs text-amber-300">
            <AlertTriangle size={13} className="mt-0.5 shrink-0" />
            <span>{status.last_error}</span>
          </p>
        )}
        <div className="mt-4 flex flex-wrap gap-2">
          <button
            type="button"
            disabled={busy !== null || !enabled}
            onClick={() => void runNow()}
            className="inline-flex items-center gap-1.5 rounded-full border border-white/10 px-3 py-1.5 text-xs text-[#d6d3d1] transition-colors hover:bg-[#2c2928] disabled:cursor-not-allowed disabled:opacity-40"
          >
            <Play size={12} /> {busy === 'run' ? 'Queueing…' : 'Back up now'}
          </button>
          <button
            type="button"
            disabled={busy !== null || status.failed === 0}
            onClick={() => void retryFailed()}
            className="inline-flex items-center gap-1.5 rounded-full border border-white/10 px-3 py-1.5 text-xs text-[#d6d3d1] transition-colors hover:bg-[#2c2928] disabled:cursor-not-allowed disabled:opacity-40"
          >
            <RefreshCw size={12} /> {busy === 'retry' ? 'Retrying…' : 'Retry failed'}
          </button>
        </div>
      </div>

      <RestoreBackupCard destination="s3" />

      <div className="rounded-2xl border border-white/5 bg-[#211f1e] p-5">
        <h3 className="mb-2 font-serif text-lg text-[#f5f0ed]">Which endpoint do I use?</h3>
        <p className="text-xs text-[#a8a29e]">
          Use the S3 API endpoint for your bucket&apos;s region, for example{' '}
          <code className="text-[#d6d3d1]">https://s3.us-east-005.backblazeb2.com</code> for B2 or{' '}
          <code className="text-[#d6d3d1]">https://s3.amazonaws.com</code> for Amazon S3. Prism
          writes parts under the key prefix; no bucket policy beyond read/write access is needed.
        </p>
        <a
          href="https://docs.aws.amazon.com/AmazonS3/latest/API/sig-v4-authenticating-requests.html"
          target="_blank"
          rel="noreferrer"
          className="mt-3 inline-flex items-center gap-1 text-[11px] text-[#a8a29e] underline decoration-white/15 hover:text-[#e7e1df]"
        >
          AWS Signature Version 4 <ExternalLink size={10} />
        </a>
      </div>
    </div>
  );
};
