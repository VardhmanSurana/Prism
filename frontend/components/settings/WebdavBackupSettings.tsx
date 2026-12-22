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

interface WebdavBackupState {
  enabled: boolean;
  url: string;
  username: string;
  has_password: boolean;
  partial_credentials: boolean;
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

async function fetchState(): Promise<WebdavBackupState> {
  const res = await fetch(api('/backups/webdav'));
  if (!res.ok) throw new Error(await errorText(res));
  return res.json();
}

const fieldClass =
  'w-full rounded-xl border border-white/5 bg-[#1a1817] px-3 py-2 text-xs text-[#e7e1df] placeholder:text-[#78716c] focus:border-white/15 focus:outline-none';

/**
 * WebdavBackupSettings - the same opt-in offsite copy as Telegram, to any
 * WebDAV server (Nextcloud, ownCloud, Box, a Synology NAS, ...). Parts are
 * stored under prism-parts/<sha prefix>/<sha256>_pN so a restore can rebuild
 * a file from the folder alone. Nothing runs until the toggle is on.
 */
export const WebdavBackupSettings: React.FC = () => {
  const [loaded, setLoaded] = useState(false);
  const [enabled, setEnabled] = useState(false);
  const [url, setUrl] = useState('');
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [hasPassword, setHasPassword] = useState(false);
  const [partialCredentials, setPartialCredentials] = useState(false);
  const [maxUploadMb, setMaxUploadMb] = useState(100);
  const [includeVideos, setIncludeVideos] = useState(true);
  const [status, setStatus] = useState<BackupStatus>(EMPTY_STATUS);
  const [busy, setBusy] = useState<'save' | 'test' | 'run' | 'retry' | null>(null);
  const [message, setMessage] = useState<{ tone: 'ok' | 'warn'; text: string } | null>(null);

  const apply = (state: WebdavBackupState) => {
    setEnabled(state.enabled);
    setUrl(state.url ?? '');
    setUsername(state.username ?? '');
    setHasPassword(state.has_password);
    setPartialCredentials(state.partial_credentials);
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
          text: err instanceof Error ? err.message : 'Could not load WebDAV settings.',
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
    const result = await send('save', '/backups/webdav', {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        enabled,
        url: url.trim(),
        username: username.trim(),
        password: password.trim() ? password.trim() : null,
        max_upload_mb: maxUploadMb,
        include_videos: includeVideos,
        ...overrides,
      }),
    });
    if (!result) return false;
    apply(result as unknown as WebdavBackupState);
    setPassword('');
    setMessage({ tone: 'ok', text: 'WebDAV settings saved.' });
    return true;
  };

  const toggle = async (next: boolean) => {
    const previous = enabled;
    setEnabled(next);
    if (!(await save({ enabled: next }))) setEnabled(previous);
  };

  const test = async () => {
    const result = await send('test', '/backups/webdav/test', { method: 'POST' });
    if (!result) return;
    setMessage({
      tone: result.ok ? 'ok' : 'warn',
      text: result.ok
        ? 'Server accepted a write, read and delete.'
        : 'The server answered but the test file did not read back intact.',
    });
  };

  const runNow = async () => {
    const result = await send('run', '/backups/webdav/run', { method: 'POST' });
    if (!result) return;
    setMessage({
      tone: 'ok',
      text: `Queued ${result.queued as number} part(s) from ${result.scanned as number} item(s). Uploading continues in the background.`,
    });
  };

  const retryFailed = async () => {
    const result = await send('retry', '/backups/webdav/retry', { method: 'POST' });
    if (!result) return;
    setMessage({ tone: 'ok', text: `Retrying ${result.retried as number} failed part(s).` });
  };

  if (!loaded) {
    return <p className="text-xs text-[#a8a29e]">Loading WebDAV settings…</p>;
  }

  return (
    <div className="space-y-6">
      <div className="rounded-2xl border border-white/5 bg-[#211f1e] p-5">
        <div className="flex items-start justify-between gap-4">
          <div className="min-w-0">
            <div className="mb-1 flex items-center gap-2">
              <Cloud size={15} className="text-[#a8a29e]" />
              <h3 className="font-serif text-lg text-[#f5f0ed]">WebDAV offsite backup</h3>
            </div>
            <p className="text-xs text-[#a8a29e]">
              A second copy of your originals on any WebDAV server you control. Parts are written
              under <code className="text-[#d6d3d1]">prism-parts/</code> named by content hash, so a
              restore can rebuild each file without an index. Off by default.
            </p>
          </div>
          <button
            type="button"
            role="switch"
            aria-checked={enabled}
            aria-label="Enable WebDAV backup"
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
        <h3 className="mb-1 font-serif text-lg text-[#f5f0ed]">Server</h3>
        <p className="mb-4 text-xs text-[#a8a29e]">
          The password is stored in Prism&apos;s encrypted vault and is never shown again. Leave it
          empty for a server that allows anonymous access.
        </p>
        <div className="grid gap-4 sm:grid-cols-2">
          <label className="flex flex-col gap-1.5 sm:col-span-2">
            <span className="text-xs font-medium text-[#f5f0ed]">Server URL</span>
            <input
              type="url"
              value={url}
              onChange={(e) => setUrl(e.target.value)}
              placeholder="https://cloud.example.com/remote.php/dav/files/me/prism"
              className={fieldClass}
            />
          </label>
          <label className="flex flex-col gap-1.5">
            <span className="text-xs font-medium text-[#f5f0ed]">Username</span>
            <input
              type="text"
              autoComplete="username"
              value={username}
              onChange={(e) => setUsername(e.target.value)}
              className={fieldClass}
            />
          </label>
          <label className="flex flex-col gap-1.5">
            <span className="text-xs font-medium text-[#f5f0ed]">Password (or app password)</span>
            <input
              type="password"
              autoComplete="new-password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              placeholder={hasPassword ? '•••••••• saved' : ''}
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
              checked={includeVideos}
              onChange={(e) => setIncludeVideos(e.target.checked)}
              className="h-4 w-4 accent-emerald-500"
            />
            Include videos
          </label>
        </div>

        {partialCredentials && (
          <p className="mt-3 flex items-start gap-1.5 text-xs text-amber-300">
            <AlertTriangle size={13} className="mt-0.5 shrink-0" />
            <span>A username is set without a password. Add a password or clear the username.</span>
          </p>
        )}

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
            disabled={busy !== null || !url.trim()}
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

      <RestoreBackupCard destination="webdav" />

      <div className="rounded-2xl border border-white/5 bg-[#211f1e] p-5">
        <h3 className="mb-2 font-serif text-lg text-[#f5f0ed]">Which URL do I use?</h3>
        <p className="text-xs text-[#a8a29e]">
          Use the folder URL your client would open, ending where Prism may write. For Nextcloud
          that is{' '}
          <code className="text-[#d6d3d1]">
            https://host/remote.php/dav/files/&lt;user&gt;/prism
          </code>
          ; most other servers accept any existing folder. Prism creates{' '}
          <code className="text-[#d6d3d1]">prism-parts/</code> inside it.
        </p>
        <a
          href="https://www.rfc-editor.org/rfc/rfc4918"
          target="_blank"
          rel="noreferrer"
          className="mt-3 inline-flex items-center gap-1 text-[11px] text-[#a8a29e] underline decoration-white/15 hover:text-[#e7e1df]"
        >
          WebDAV (RFC 4918) <ExternalLink size={10} />
        </a>
      </div>
    </div>
  );
};
