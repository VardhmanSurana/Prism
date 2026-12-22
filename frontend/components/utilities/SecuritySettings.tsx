import React, { useCallback, useEffect, useState } from 'react';
import {
  Check,
  Copy,
  Eye,
  EyeOff,
  KeyRound,
  LogOut,
  RefreshCw,
  RotateCcw,
  Save,
  ShieldAlert,
  ShieldCheck,
  Users,
} from 'lucide-react';
import { apiClient } from '../../services/apiClient';
import { useAuthStore } from '../../store/authStore';
import { Switch } from '../ui/Switch';

interface SessionRow {
  id: number;
  user_id: number;
  username: string;
  role: string;
  created_at: number;
  last_seen_at: number;
  expires_at: number;
  label: string | null;
  client_ip: string | null;
  current: boolean;
}

interface KeySettings {
  enabled: boolean;
  api_key_masked: string;
  has_key: boolean;
}

interface GateSettings {
  trust_loopback: boolean;
  setup_token_set: boolean;
  caller_is_loopback: boolean;
  caller_kind: string | null;
  api_key_protection: boolean;
}

type Status = { type: 'ok' | 'error'; message: string } | null;
type Busy =
  | 'reveal'
  | 'generate'
  | 'save'
  | 'toggle'
  | 'trust'
  | 'setup'
  | 'revoke'
  | 'refresh'
  | null;

const relative = (unixSeconds: number): string => {
  const delta = Math.floor(Date.now() / 1000) - unixSeconds;
  const future = delta < 0;
  const abs = Math.abs(delta);
  if (abs < 60) return 'just now';
  const units: [number, string][] = [
    [86_400 * 30, 'month'],
    [86_400, 'day'],
    [3_600, 'hour'],
    [60, 'minute'],
  ];
  for (const [secs, name] of units) {
    if (abs >= secs) {
      const count = Math.round(abs / secs);
      const phrase = `${count} ${name}${count === 1 ? '' : 's'}`;
      return future ? `in ${phrase}` : `${phrase} ago`;
    }
  }
  return 'just now';
};

const CARD = 'rounded-xl border border-[rgba(255,255,255,0.06)] bg-[#211f1e] p-5 space-y-4';
const HEADING = 'font-mono text-xs uppercase tracking-wider text-[#a8a29e] font-medium';
const LABEL = 'font-mono text-[10px] uppercase tracking-wider text-[#78716c]';
const INPUT =
  'w-full bg-[#171615] border border-[rgba(255,255,255,0.06)] rounded-lg px-3 py-2 text-sm text-[#f5f0ed] focus:outline-none focus:border-[#e5a93c]';
const BUTTON =
  'inline-flex items-center gap-2 rounded-lg px-3 py-1.5 text-[11px] font-medium transition bg-[#2a2726] hover:bg-[#332f2e] text-[#a8a29e] disabled:opacity-50';

/**
 * Everything about *who may open this library*: the account you signed in with,
 * the devices that hold a session, the password behind them, and the two
 * server-wide switches (API key, loopback trust). Directory and model knobs stay
 * in Advanced Configuration; this panel is only about access.
 */
export const SecuritySettings: React.FC = () => {
  const account = useAuthStore((s) => s.account);
  const logout = useAuthStore((s) => s.logout);
  const changePassword = useAuthStore((s) => s.changePassword);
  const revokeSession = useAuthStore((s) => s.revokeSession);
  const revokeEverywhere = useAuthStore((s) => s.revokeEverywhere);

  const [sessions, setSessions] = useState<SessionRow[] | null>(null);
  const [gate, setGate] = useState<GateSettings | null>(null);
  const [keys, setKeys] = useState<KeySettings | null>(null);
  const [status, setStatus] = useState<Status>(null);

  const [currentPassword, setCurrentPassword] = useState('');
  const [newPassword, setNewPassword] = useState('');
  const [confirmPassword, setConfirmPassword] = useState('');
  const [changing, setChanging] = useState(false);

  const [revealedKey, setRevealedKey] = useState<string | null>(null);
  const [copiedKey, setCopiedKey] = useState(false);
  const [keyInput, setKeyInput] = useState('');
  const [setupTokenInput, setSetupTokenInput] = useState('');
  const [busy, setBusy] = useState<Busy>(null);

  const load = useCallback(async () => {
    const [rows, settings, security] = await Promise.all([
      apiClient.get<SessionRow[]>('/api/v1/auth/sessions').catch(() => []),
      apiClient.get<GateSettings>('/api/v1/auth/settings').catch(() => null),
      apiClient.get<KeySettings>('/api/v1/settings/security').catch(() => null),
    ]);
    setSessions(rows);
    setGate(settings);
    setKeys(security);
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const run = async (kind: Exclude<Busy, null>, action: () => Promise<void>): Promise<void> => {
    setBusy(kind);
    setStatus(null);
    try {
      await action();
    } catch (error) {
      console.error('[SecuritySettings]', error);
      setStatus({ type: 'error', message: 'The server refused that request.' });
    } finally {
      setBusy(null);
    }
  };

  const handleReveal = () =>
    run('reveal', async () => {
      if (revealedKey) {
        setRevealedKey(null);
        return;
      }
      const data = await apiClient.get<{ api_key: string }>('/api/v1/settings/security/reveal');
      setRevealedKey(data.api_key);
    });

  const handleCopy = async (): Promise<void> => {
    let value = revealedKey;
    if (!value) {
      try {
        value = (await apiClient.get<{ api_key: string }>('/api/v1/settings/security/reveal')).api_key;
      } catch {
        setStatus({ type: 'error', message: 'No API key is stored yet.' });
        return;
      }
    }
    await navigator.clipboard.writeText(value);
    setCopiedKey(true);
    setTimeout(() => setCopiedKey(false), 2500);
  };

  const handleGenerate = () =>
    run('generate', async () => {
      if (!window.confirm('Regenerate the API key? Every client using the old key needs the new one.')) return;
      const data = await apiClient.post<{ api_key: string }>('/api/v1/settings/security/generate', {});
      setRevealedKey(data.api_key);
      setStatus({ type: 'ok', message: 'New API key generated and encrypted at rest.' });
      await load();
    });

  const handleSaveKey = () =>
    run('save', async () => {
      if (!keys) return;
      await apiClient.post('/api/v1/settings/security', {
        enabled: keys.enabled,
        api_key: keyInput.trim() ? keyInput.trim() : undefined,
      });
      setKeyInput('');
      setRevealedKey(null);
      setStatus({ type: 'ok', message: 'API key stored encrypted in the vault.' });
      await load();
    });

  const handleToggleKey = () =>
    run('toggle', async () => {
      if (!keys) return;
      await apiClient.post('/api/v1/settings/security', { enabled: !keys.enabled });
      setStatus({
        type: 'ok',
        message: keys.enabled
          ? 'API key protection off. Signed-in and local clients are unaffected.'
          : 'API key protection on. It is one accepted credential, not a replacement for signing in.',
      });
      await load();
    });

  const handleToggleTrust = () =>
    run('trust', async () => {
      if (!gate) return;
      await apiClient.post('/api/v1/auth/settings', { trust_loopback: !gate.trust_loopback });
      setStatus({
        type: 'ok',
        message: gate.trust_loopback
          ? 'This machine now needs an account like any other device.'
          : 'Local clients are trusted again — no credential leaves this machine.',
      });
      await load();
    });

  const handleSaveSetupToken = () =>
    run('setup', async () => {
      if (!gate) return;
      const token = setupTokenInput.trim();
      await apiClient.post('/api/v1/auth/settings', {
        trust_loopback: gate.trust_loopback,
        setup_token: token,
      });
      setSetupTokenInput('');
      setStatus({
        type: 'ok',
        message: token
          ? 'First-run setup now needs this token. Keep it somewhere safe.'
          : 'The setup token was cleared. On the next restart Prism will generate a fresh code.'
      });
      await load();
    });

  const handleRevoke = (row: SessionRow) =>
    run('revoke', async () => {
      const outcome = await revokeSession(row.id);
      if (!outcome.ok) {
        setStatus({ type: 'error', message: outcome.error || 'That session could not be revoked.' });
        return;
      }
      setStatus({ type: 'ok', message: 'That device is signed out.' });
      await load();
    });

  const handleRevokeEverywhere = () =>
    run('revoke', async () => {
      if (!window.confirm('Sign out every other device on this account?')) return;
      const outcome = await revokeEverywhere();
      if (!outcome.ok) {
        setStatus({ type: 'error', message: outcome.error || 'Could not sign out the other devices.' });
        return;
      }
      setStatus({ type: 'ok', message: 'Other devices must sign in again.' });
      await load();
    });

  const handleChangePassword = async (event: React.FormEvent) => {
    event.preventDefault();
    if (newPassword.length < 8) {
      setStatus({ type: 'error', message: 'Use at least 8 characters.' });
      return;
    }
    if (newPassword !== confirmPassword) {
      setStatus({ type: 'error', message: 'The two new passwords do not match.' });
      return;
    }
    setChanging(true);
    setStatus(null);
    const outcome = await changePassword(currentPassword, newPassword);
    setChanging(false);
    if (!outcome.ok) {
      setStatus({ type: 'error', message: outcome.error || 'The password could not be changed.' });
      return;
    }
    setCurrentPassword('');
    setNewPassword('');
    setConfirmPassword('');
    setStatus({ type: 'ok', message: 'Password changed. Every other device was signed out.' });
    await load();
  };

  const localOnly = !!gate && !gate.caller_is_loopback;
  const isSignedIn = account?.kind === 'session';

  return (
    <div className="space-y-6">
      {status && (
        <div
          role="status"
          className={`flex items-center gap-2 rounded-lg border px-4 py-3 text-xs ${
            status.type === 'ok'
              ? 'border-emerald-500/20 bg-emerald-500/10 text-emerald-400'
              : 'border-rose-500/20 bg-rose-500/10 text-rose-400'
          }`}
        >
          {status.type === 'ok' ? <Check size={14} /> : <ShieldAlert size={14} />}
          <span>{status.message}</span>
        </div>
      )}

      {/* ── Account ─────────────────────────────────────────────────────── */}
      <section className={CARD}>
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            <ShieldCheck size={16} className="text-[#e5a93c]" />
            <h3 className={HEADING}>Account & Access</h3>
          </div>
          {isSignedIn && (
            <button type="button" className={BUTTON} onClick={() => void logout()}>
              <LogOut size={13} />
              Sign out of this device
            </button>
          )}
        </div>

        <div className="grid gap-3 sm:grid-cols-2">
          <div className="rounded-lg bg-[#171615] border border-[rgba(255,255,255,0.06)] px-3 py-2.5">
            <div className={LABEL}>Signed in as</div>
            <div className="mt-1 font-mono text-sm text-[#f5f0ed]">
              {account?.username || (account?.kind === 'loopback' ? 'This machine' : 'Nobody')}
            </div>
          </div>
          <div className="rounded-lg bg-[#171615] border border-[rgba(255,255,255,0.06)] px-3 py-2.5">
            <div className={LABEL}>How the server knows you</div>
            <div className="mt-1 font-mono text-sm text-[#f5f0ed]">
              {account?.kind === 'loopback'
                ? 'Local machine — trusted without a credential'
                : account?.kind === 'api_key'
                  ? 'API key'
                  : isSignedIn
                    ? `Session token (${account?.role})`
                    : 'No credential'}
            </div>
          </div>
        </div>

        <p className="text-xs text-[#78716c] leading-relaxed">
          Sessions last 30 days, slide forward as you use them, and stop working the moment you sign
          out, change your password, or revoke them below.
        </p>
      </section>

      {/* ── Devices ─────────────────────────────────────────────────────── */}
      <section className={CARD}>
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            <Users size={16} className="text-[#e5a93c]" />
            <h3 className={HEADING}>Signed-In Devices</h3>
          </div>
          <div className="flex items-center gap-2">
            <button type="button" className={BUTTON} onClick={() => void load()} disabled={busy !== null}>
              <RefreshCw size={13} />
              Refresh
            </button>
            {isSignedIn && (
              <button
                type="button"
                className={`${BUTTON} text-[#f87171] hover:text-[#fca5a5]`}
                onClick={handleRevokeEverywhere}
                disabled={busy !== null}
              >
                Sign out everywhere
              </button>
            )}
          </div>
        </div>

        {sessions === null ? (
          <p className="text-xs text-[#78716c]">Loading…</p>
        ) : sessions.length === 0 ? (
          <p className="text-xs text-[#78716c]">
            No sessions recorded. Any device that signs in appears here.
          </p>
        ) : (
          <div className="overflow-x-auto">
            <table className="w-full text-left text-xs">
              <thead>
                <tr className="text-[#78716c] font-mono uppercase tracking-wider">
                  <th className="py-2 pr-4 font-normal">Device</th>
                  <th className="py-2 pr-4 font-normal">Account</th>
                  <th className="py-2 pr-4 font-normal">Address</th>
                  <th className="py-2 pr-4 font-normal">Last seen</th>
                  <th className="py-2 pr-4 font-normal">Expires</th>
                  <th className="py-2 font-normal" />
                </tr>
              </thead>
              <tbody>
                {sessions.map((row) => (
                  <tr key={row.id} className="border-t border-[rgba(255,255,255,0.06)] text-[#a8a29e]">
                    <td className="py-2.5 pr-4 text-[#f5f0ed]">{row.label || 'Unknown device'}</td>
                    <td className="py-2.5 pr-4">{row.username}</td>
                    <td className="py-2.5 pr-4 font-mono">{row.client_ip || '—'}</td>
                    <td className="py-2.5 pr-4">{relative(row.last_seen_at)}</td>
                    <td className="py-2.5 pr-4">{relative(row.expires_at)}</td>
                    <td className="py-2.5 text-right">
                      {row.current ? (
                        <span className="font-mono text-[10px] uppercase text-emerald-400">this device</span>
                      ) : (
                        <button
                          type="button"
                          onClick={() => handleRevoke(row)}
                          disabled={busy !== null}
                          className="font-mono text-[10px] uppercase tracking-wider text-[#f87171] hover:text-[#fca5a5] disabled:opacity-50"
                        >
                          revoke
                        </button>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </section>

      {/* ── Password ────────────────────────────────────────────────────── */}
      {isSignedIn && (
        <section className={CARD}>
          <div className="flex items-center gap-2">
            <KeyRound size={16} className="text-[#e5a93c]" />
            <h3 className={HEADING}>Change Password</h3>
          </div>
          <form onSubmit={handleChangePassword} className="space-y-3">
            <input
              type="password"
              value={currentPassword}
              onChange={(e) => setCurrentPassword(e.target.value)}
              placeholder="Current password"
              autoComplete="current-password"
              required
              className={INPUT}
            />
            <div className="grid gap-3 sm:grid-cols-2">
              <input
                type="password"
                value={newPassword}
                onChange={(e) => setNewPassword(e.target.value)}
                placeholder="New password (8+ characters)"
                autoComplete="new-password"
                required
                className={INPUT}
              />
              <input
                type="password"
                value={confirmPassword}
                onChange={(e) => setConfirmPassword(e.target.value)}
                placeholder="Repeat new password"
                autoComplete="new-password"
                required
                className={INPUT}
              />
            </div>
            <button
              type="submit"
              disabled={changing}
              className="inline-flex items-center gap-2 rounded-lg bg-[#e5a93c] px-4 py-2 text-xs font-semibold text-[#151312] transition hover:bg-[#d4972b] disabled:opacity-50"
            >
              <Save size={14} />
              {changing ? 'Working…' : 'Change password'}
            </button>
          </form>
          <p className="text-xs text-[#78716c]">
            Your own device stays signed in; every other one is revoked and has to sign in again.
          </p>
        </section>
      )}

      {/* ── API key ─────────────────────────────────────────────────────── */}
      <section className={CARD}>
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            <KeyRound size={16} className="text-[#e5a93c]" />
            <h3 className={HEADING}>API Key</h3>
          </div>
          <Switch
            label="Require API key"
            checked={!!keys?.enabled}
            onToggle={handleToggleKey}
            disabled={busy !== null || !keys}
          />
        </div>

        <p className="text-xs text-[#78716c] leading-relaxed">
          A key is an accepted credential <span className="text-[#a8a29e]">alongside</span> a signed-in
          session — it does not replace one, and turning it on does not lock the app out. Use it for the
          CLI, scripts, and other machines that have no browser to sign in with.
        </p>

        <div className="space-y-2 pt-1 border-t border-[rgba(255,255,255,0.06)]">
          <div className="flex items-center justify-between">
            <span className={LABEL}>Current key</span>
            <div className="flex items-center gap-2">
              <button type="button" onClick={handleReveal} disabled={busy === 'reveal'} className="inline-flex items-center gap-1 text-[11px] font-mono text-[#a8a29e] hover:text-[#e5a93c] transition">
                {revealedKey ? <EyeOff size={13} /> : <Eye size={13} />}
                {revealedKey ? 'Hide' : 'Reveal'}
              </button>
              <button type="button" onClick={() => void handleCopy()} className="inline-flex items-center gap-1 text-[11px] font-mono text-[#a8a29e] hover:text-[#e5a93c] transition">
                {copiedKey ? <Check size={13} className="text-emerald-400" /> : <Copy size={13} />}
                {copiedKey ? 'Copied' : 'Copy'}
              </button>
              <button type="button" onClick={handleGenerate} disabled={busy === 'generate'} className="inline-flex items-center gap-1 text-[11px] font-mono text-[#a8a29e] hover:text-[#f87171] transition">
                <RotateCcw size={13} className={busy === 'generate' ? 'animate-spin' : ''} />
                Regenerate
              </button>
            </div>
          </div>
          <div className="bg-[#171615] border border-[rgba(255,255,255,0.06)] rounded-lg px-3 py-2 font-mono text-sm text-[#f5f0ed] select-all truncate">
            {revealedKey || keys?.api_key_masked || '••••••••'}
          </div>
        </div>

        <label className="block space-y-1">
          <span className={LABEL}>Custom key (optional — leave empty to keep the current one)</span>
          <div className="flex gap-2">
            <input
              type="password"
              value={keyInput}
              onChange={(e) => setKeyInput(e.target.value)}
              autoComplete="off"
              placeholder="Paste a key to replace the generated one"
              className={INPUT}
            />
            <button
              type="button"
              onClick={handleSaveKey}
              disabled={busy !== null || !keyInput.trim()}
              className={BUTTON}
            >
              Save
            </button>
          </div>
        </label>
      </section>

      {/* ── Loopback trust ──────────────────────────────────────────────── */}
      <section className={CARD}>
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            <ShieldAlert size={16} className="text-[#e5a93c]" />
            <h3 className={HEADING}>Trust This Machine</h3>
          </div>
          <Switch
            label="Trust local clients"
            checked={!!gate?.trust_loopback}
            onToggle={handleToggleTrust}
            disabled={busy !== null || !gate || localOnly}
          />
        </div>
        <p className="text-xs text-[#78716c] leading-relaxed">
          While this is on, the machine running the Prism server is answered on its network address
          alone: any process on it can read the whole library and reset the administrator password.
          That is the local-first design, and the right setting unless other people have accounts on
          this machine — turn it off to make the server ask for a sign-in like any other device.
        </p>
        {localOnly && (
          <p className="text-xs text-amber-400/80">
            Only a client on the server itself can change this.
          </p>
        )}
      </section>

      {/* ── First-run setup token ───────────────────────────────────────── */}
      <section className={CARD}>
        <div className="flex items-center gap-2">
          <KeyRound size={16} className="text-[#e5a93c]" />
          <h3 className={HEADING}>First-Run Setup Token</h3>
        </div>
        <p className="text-xs text-[#78716c] leading-relaxed">
          Prism generates a setup code on first boot so remote clients cannot claim the library
          without it; a browser on the server machine still claims with no code. Set a token here
          to replace the generated code (and remove setup-code.txt). Leave it empty to clear it.
        </p>
        <div className="flex flex-wrap items-center gap-2">
          <input
            type="password"
            autoComplete="new-password"
            value={setupTokenInput}
            onChange={(e) => setSetupTokenInput(e.target.value)}
            placeholder={gate?.setup_token_set ? '•••••••• set' : 'No token set'}
            className={`${INPUT} max-w-sm`}
            disabled={busy !== null || !gate || localOnly}
          />
          <button
            type="button"
            onClick={() => void handleSaveSetupToken()}
            disabled={busy !== null || !gate || localOnly}
            className={BUTTON}
          >
            {busy === 'setup' ? 'Saving…' : setupTokenInput.trim() ? 'Set token' : 'Clear token'}
          </button>
        </div>
        <p className="text-[11px] text-[#78716c]">
          {gate?.setup_token_set
            ? 'A setup code is required for remote claims.'
            : 'No setup code: remote claims are open until someone claims the library.'}
        </p>
        {localOnly && (
          <p className="text-xs text-amber-400/80">
            Only a client on the server itself can change this.
          </p>
        )}
      </section>
    </div>
  );
};
