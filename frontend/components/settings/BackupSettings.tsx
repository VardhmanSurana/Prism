import React, { useEffect, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  ExternalLink,
  Play,
  RefreshCw,
  Send,
  ShieldCheck,
} from 'lucide-react';
import { API_BASE } from '../../constants';

interface BackupStatus {
  pending: number;
  uploaded: number;
  failed: number;
  skipped: number;
  bytes_uploaded: number;
  last_error: string | null;
}

interface TelegramBackupState {
  enabled: boolean;
  chat_id: string;
  has_token: boolean;
  max_upload_mb: number;
  max_upload_mb_limit: number;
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

async function fetchState(): Promise<TelegramBackupState> {
  const res = await fetch(api('/backups/telegram'));
  if (!res.ok) throw new Error(await errorText(res));
  return res.json();
}

async function fetchStatus(): Promise<BackupStatus> {
  const res = await fetch(api('/backups/telegram/status'));
  if (!res.ok) throw new Error(await errorText(res));
  return res.json();
}

/**
 * BackupSettings - Opt-in offsite copy of originals to a private Telegram
 * channel. Uploads are documents (no recompression); large files are split into
 * parts. Nothing runs until the toggle is on.
 */
export const BackupSettings: React.FC = () => {
  const [loaded, setLoaded] = useState(false);
  const [enabled, setEnabled] = useState(false);
  const [chatId, setChatId] = useState('');
  const [botToken, setBotToken] = useState('');
  const [hasToken, setHasToken] = useState(false);
  const [maxUploadMb, setMaxUploadMb] = useState(20);
  const [maxUploadLimit, setMaxUploadLimit] = useState(20);
  const [includeVideos, setIncludeVideos] = useState(true);
  const [status, setStatus] = useState<BackupStatus>(EMPTY_STATUS);
  const [busy, setBusy] = useState<'save' | 'test' | 'run' | 'retry' | null>(null);
  const [message, setMessage] = useState<{ tone: 'ok' | 'warn'; text: string } | null>(null);

  useEffect(() => {
    let cancelled = false;
    fetchState()
      .then((state) => {
        if (cancelled) return;
        setEnabled(state.enabled);
        setChatId(state.chat_id ?? '');
        setHasToken(state.has_token);
        setMaxUploadMb(state.max_upload_mb);
        setMaxUploadLimit(state.max_upload_mb_limit);
        setIncludeVideos(state.include_videos);
        setStatus(state.status ?? EMPTY_STATUS);
      })
      .catch((err: unknown) =>
        setMessage({ tone: 'warn', text: err instanceof Error ? err.message : 'Could not load backup settings.' })
      )
      .finally(() => {
        if (!cancelled) setLoaded(true);
      });
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    if (!enabled) return;
    let cancelled = false;
    const tick = () => {
      fetchStatus()
        .then((next) => {
          if (!cancelled) setStatus(next);
        })
        .catch(() => {
          /* transient; the next tick retries */
        });
    };
    const id = window.setInterval(tick, 5000);
    return () => {
      cancelled = true;
      window.clearInterval(id);
    };
  }, [enabled]);

  const payload = (overrides: Record<string, unknown> = {}) => ({
    enabled,
    chat_id: chatId.trim(),
    bot_token: botToken.trim() ? botToken.trim() : null,
    max_upload_mb: maxUploadMb,
    include_videos: includeVideos,
    ...overrides,
  });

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
    const result = await send('save', '/backups/telegram', {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload(overrides)),
    });
    if (!result) return false;
    const state = result as unknown as TelegramBackupState;
    setEnabled(state.enabled);
    setChatId(state.chat_id ?? '');
    setHasToken(state.has_token);
    setMaxUploadMb(state.max_upload_mb);
    setMaxUploadLimit(state.max_upload_mb_limit);
    setIncludeVideos(state.include_videos);
    setStatus(state.status ?? EMPTY_STATUS);
    setBotToken('');
    setMessage({ tone: 'ok', text: 'Backup settings saved.' });
    return true;
  };

  const toggle = async (next: boolean) => {
    const previous = enabled;
    setEnabled(next);
    if (!(await save({ enabled: next }))) setEnabled(previous);
  };

  const test = async () => {
    const result = await send('test', '/backups/telegram/test', { method: 'POST' });
    if (!result) return;
    const bot = result.bot as { username?: string } | undefined;
    const chat = result.chat as { title?: string; id?: number } | null;
    setMessage({
      tone: 'ok',
      text: chat?.title
        ? `Connected to @${bot?.username ?? 'bot'} and channel “${chat.title}”.`
        : `Connected to @${bot?.username ?? 'bot'}. Add a channel ID to verify the channel.`,
    });
  };

  const runNow = async () => {
    const result = await send('run', '/backups/telegram/run', { method: 'POST' });
    if (!result) return;
    setMessage({
      tone: 'ok',
      text: `Queued ${result.queued as number} part(s) from ${result.scanned as number} item(s). Uploading continues in the background.`,
    });
  };

  const retryFailed = async () => {
    const result = await send('retry', '/backups/telegram/retry', { method: 'POST' });
    if (!result) return;
    setMessage({ tone: 'ok', text: `Retrying ${result.retried as number} failed part(s).` });
  };

  if (!loaded) {
    return <p className="text-xs text-[#a8a29e]">Loading backup settings…</p>;
  }

  const fieldClass =
    'w-full rounded-xl border border-white/5 bg-[#1a1817] px-3 py-2 text-xs text-[#e7e1df] placeholder:text-[#78716c] focus:border-white/15 focus:outline-none';

  return (
    <div className="space-y-6">
      <div className="rounded-2xl border border-white/5 bg-[#211f1e] p-5">
        <div className="flex items-start justify-between gap-4">
          <div className="min-w-0">
            <div className="mb-1 flex items-center gap-2">
              <Send size={15} className="text-[#a8a29e]" />
              <h3 className="font-serif text-lg text-[#f5f0ed]">Telegram offsite backup</h3>
            </div>
            <p className="text-xs text-[#a8a29e]">
              A secondary copy of your originals in a private channel. Files are sent as documents,
              so nothing is recompressed, and large files are split into parts. This is off by
              default: nothing is uploaded until you enable it.
            </p>
          </div>
          <button
            type="button"
            role="switch"
            aria-checked={enabled}
            aria-label="Enable Telegram backup"
            disabled={busy === 'save'}
            onClick={() => void toggle(!enabled)}
            className={`relative mt-1 h-6 w-11 shrink-0 rounded-full border transition-colors disabled:opacity-50 ${
              enabled ? 'border-emerald-400/40 bg-emerald-500/70' : 'border-white/10 bg-[#2c2928]'
            }`}
          >
            <span
              className={`absolute top-0.5 h-4.5 w-4.5 rounded-full bg-[#f5f0ed] transition-all ${
                enabled ? 'left-[22px]' : 'left-0.5'
              }`}
              style={{ width: 18, height: 18 }}
            />
          </button>
        </div>
        <div className="mt-3 flex items-center gap-1.5 text-[11px] text-[#78716c]">
          <ShieldCheck size={12} />
          <span>
            {enabled ? 'Backup is enabled.' : 'Backup is off. Imports will not be uploaded.'}
          </span>
        </div>
      </div>

      <div className="rounded-2xl border border-white/5 bg-[#211f1e] p-5">
        <h3 className="mb-1 font-serif text-lg text-[#f5f0ed]">Connection</h3>
        <p className="mb-4 text-xs text-[#a8a29e]">
          The token is stored in Prism&apos;s encrypted vault and is never shown again.
        </p>

        <div className="grid gap-4 sm:grid-cols-2">
          <label className="flex flex-col gap-1.5">
            <span className="text-xs font-medium text-[#f5f0ed]">Bot token</span>
            <input
              type="password"
              autoComplete="new-password"
              value={botToken}
              onChange={(e) => setBotToken(e.target.value)}
              placeholder={hasToken ? '•••••••• saved' : '123456789:AA…'}
              className={fieldClass}
            />
          </label>
          <label className="flex flex-col gap-1.5">
            <span className="text-xs font-medium text-[#f5f0ed]">Channel ID</span>
            <input
              type="text"
              value={chatId}
              onChange={(e) => setChatId(e.target.value)}
              placeholder="-1001234567890"
              className={fieldClass}
            />
          </label>
          <label className="flex flex-col gap-1.5">
            <span className="text-xs font-medium text-[#f5f0ed]">
              Max part size (MB, up to {maxUploadLimit})
            </span>
            <input
              type="number"
              min={1}
              max={maxUploadLimit}
              value={maxUploadMb}
              onChange={(e) => setMaxUploadMb(Math.max(1, Math.min(maxUploadLimit, Number(e.target.value) || 1)))}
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
            disabled={busy !== null || !hasToken}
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
        <h3 className="mb-2 font-serif text-lg text-[#f5f0ed]">Get a bot and a channel</h3>
        <ol className="list-decimal space-y-2 pl-5 text-xs text-[#a8a29e]">
          <li>
            Create a bot with{' '}
            <a
              href="https://t.me/BotFather"
              target="_blank"
              rel="noreferrer"
              className="inline-flex items-center gap-1 text-[#d6d3d1] underline decoration-white/20 hover:text-[#f5f0ed]"
            >
              @BotFather <ExternalLink size={11} />
            </a>{' '}
            and copy its token.
          </li>
          <li>Create a private channel in Telegram and add the bot as an administrator with “Post messages”.</li>
          <li>
            Find the channel ID: open any message link (or forward a channel post) and use the
            numeric ID, prefixed with <code className="text-[#d6d3d1]">-100</code>. A public channel
            can also be addressed as <code className="text-[#d6d3d1]">@username</code>.
          </li>
        </ol>
        <div className="mt-3 flex flex-wrap gap-3 text-[11px]">
          <a
            href="https://core.telegram.org/bots"
            target="_blank"
            rel="noreferrer"
            className="inline-flex items-center gap-1 text-[#a8a29e] underline decoration-white/15 hover:text-[#e7e1df]"
          >
            Bot API documentation <ExternalLink size={10} />
          </a>
          <a
            href="https://core.telegram.org/bots/api#senddocument"
            target="_blank"
            rel="noreferrer"
            className="inline-flex items-center gap-1 text-[#a8a29e] underline decoration-white/15 hover:text-[#e7e1df]"
          >
            sendDocument limits <ExternalLink size={10} />
          </a>
          <a
            href="https://core.telegram.org/bots/api#getchat"
            target="_blank"
            rel="noreferrer"
            className="inline-flex items-center gap-1 text-[#a8a29e] underline decoration-white/15 hover:text-[#e7e1df]"
          >
            Channel IDs (getChat) <ExternalLink size={10} />
          </a>
        </div>
        <p className="mt-3 text-[11px] leading-relaxed text-[#78716c]">
          Note: a private channel is access-controlled but not end-to-end encrypted. Telegram stores
          the files on its servers. Keep the local library as your primary copy.
        </p>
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
        {enabled && (
          <p className="mt-3 text-[11px] text-[#78716c]">
            New imports are queued automatically while this is on. Turn it off to stop.
          </p>
        )}
      </div>
    </div>
  );
};
