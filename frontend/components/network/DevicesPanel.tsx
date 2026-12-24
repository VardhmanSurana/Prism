import React, { useCallback, useEffect, useState } from 'react';
import { Link2, Loader2, Plus, RefreshCw, Trash2, Wifi, WifiOff, KeyRound, Shuffle } from 'lucide-react';
import { API_BASE } from '@/constants';

interface Peer {
  peer_id: string;
  hostname: string | null;
  device_type: string | null;
  paired_at: string | null;
  status: string | null;
  host: string | null;
  port: number | null;
  last_sync_at: string | null;
  last_sync_summary: string | null;
}

interface SyncResult {
  imported: number;
  pushed: number;
  skipped: number;
  errors: string[];
}

const api = (path: string) => `${API_BASE}/api/v1${path}`;

function when(iso: string | null): string {
  if (!iso) return 'never';
  const then = new Date(iso.endsWith('Z') || iso.includes('+') ? iso : `${iso}Z`);
  if (Number.isNaN(then.getTime())) return 'unknown';
  const minutes = Math.round((Date.now() - then.getTime()) / 60000);
  if (minutes < 1) return 'just now';
  if (minutes < 60) return `${minutes} min ago`;
  const hours = Math.round(minutes / 60);
  if (hours < 24) return `${hours} h ago`;
  return `${Math.round(hours / 24)} d ago`;
}

/**
 * DevicesPanel - the other Prism instances this machine knows about.
 *
 * A peer is added by its LAN address; the server probes it, learns its peer
 * id and keeps the address, so "Sync now" works without retyping anything.
 * The sync is two-way: files the peer has and we lack are pulled, files we
 * have and it lacks are pushed, and anything with the same SHA-256 is left
 * alone.
 */
export const DevicesPanel: React.FC = () => {
  const [peers, setPeers] = useState<Peer[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [result, setResult] = useState<string | null>(null);
  const [host, setHost] = useState('');
  const [port, setPort] = useState('8269');
  const [name, setName] = useState('');
  const [pin, setPin] = useState('');
  const [pinSet, setPinSet] = useState(false);
  const [pinSaved, setPinSaved] = useState(false);

  const loadPin = useCallback(async () => {
    try {
      const res = await fetch(api('/settings/lan-pin'));
      if (!res.ok) return;
      const body = (await res.json()) as { pin_set?: boolean };
      setPinSet(Boolean(body.pin_set));
    } catch {
      // The PIN is optional; a failure here must not break the panel.
    }
  }, []);

  useEffect(() => {
    void loadPin();
  }, [loadPin]);

  const savePin = useCallback(async () => {
    setBusy('pin');
    setError(null);
    try {
      const res = await fetch(api('/settings/lan-pin'), {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ pin }),
      });
      const body = await res.json().catch(() => null);
      if (!res.ok) {
        throw new Error(body?.error || `Could not save the PIN (HTTP ${res.status}).`);
      }
      setPinSet(Boolean(body?.pin_set));
      setPin('');
      setPinSaved(true);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Could not save the PIN.');
    } finally {
      setBusy(null);
    }
  }, [pin]);

  const randomPin = useCallback(() => {
    const bytes = new Uint8Array(8);
    crypto.getRandomValues(bytes);
    setPin(Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join(''));
  }, []);

  const load = useCallback(async () => {
    setError(null);
    try {
      const res = await fetch(api('/lan/peers'));
      if (!res.ok) throw new Error(`Could not load devices (HTTP ${res.status})`);
      const body = (await res.json()) as { peers?: Peer[] };
      setPeers(body.peers ?? []);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Could not load devices.');
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const addPeer = useCallback(async () => {
    const trimmed = host.trim();
    if (!trimmed) {
      setError('Enter the address of the other Prism, for example 192.168.1.20.');
      return;
    }
    setBusy('add');
    setError(null);
    setResult(null);
    try {
      const res = await fetch(api('/lan/peers'), {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({
          host: trimmed,
          port: Number(port) || 8269,
          hostname: name.trim() || undefined,
        }),
      });
      const body = await res.json().catch(() => null);
      if (!res.ok) {
        throw new Error(body?.error || `Could not pair with that address (HTTP ${res.status}).`);
      }
      setHost('');
      setName('');
      setResult(`Paired with ${body?.hostname || trimmed}.`);
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Could not pair with that address.');
    } finally {
      setBusy(null);
    }
  }, [host, port, name, load]);

  const syncNow = useCallback(
    async (peer: Peer) => {
      setBusy(peer.peer_id);
      setError(null);
      setResult(null);
      try {
        const res = await fetch(api(`/lan/peers/${encodeURIComponent(peer.peer_id)}/sync`), {
          method: 'POST',
          headers: { 'content-type': 'application/json' },
          body: JSON.stringify({}),
        });
        const body = (await res.json().catch(() => null)) as SyncResult | null;
        if (!res.ok) {
          throw new Error(body?.errors?.[0] || `Sync failed (HTTP ${res.status}).`);
        }
        const summary = body ?? { imported: 0, pushed: 0, skipped: 0, errors: [] };
        setResult(
          `${peer.hostname || 'Device'}: ${summary.imported} pulled, ${summary.pushed} pushed, ${summary.skipped} already in sync.`,
        );
        await load();
      } catch (err) {
        setError(err instanceof Error ? err.message : 'Sync failed.');
      } finally {
        setBusy(null);
      }
    },
    [load],
  );

  const forget = useCallback(
    async (peer: Peer) => {
      setBusy(peer.peer_id);
      setError(null);
      try {
        const res = await fetch(api(`/lan/peers/${encodeURIComponent(peer.peer_id)}`), {
          method: 'DELETE',
        });
        if (!res.ok) throw new Error(`Could not remove the device (HTTP ${res.status}).`);
        await load();
      } catch (err) {
        setError(err instanceof Error ? err.message : 'Could not remove the device.');
      } finally {
        setBusy(null);
      }
    },
    [load],
  );

  return (
    <div className="space-y-6">
      <div className="p-5 rounded-2xl bg-[#211f1e] border border-white/5">
        <div className="flex items-center gap-2 mb-1">
          <Link2 size={15} className="text-[#a8a29e]" />
          <h3 className="font-serif text-lg text-[#f5f0ed]">Connected devices</h3>
        </div>
        <p className="mb-4 text-[12px] leading-relaxed text-[#a8a29e]">
          Pair another Prism on the same network to move photos between the two. Syncing is
          two-way: whatever one side is missing is copied over, and identical files are left
          alone. Nothing leaves your network.
        </p>

        {loading ? (
          <div className="flex items-center gap-2 text-[12px] text-[#78716c]">
            <Loader2 size={13} className="animate-spin" /> Loading devices…
          </div>
        ) : peers.length === 0 ? (
          <div className="flex items-center gap-2 rounded-lg border border-dashed border-white/10 px-3 py-3 text-[12px] text-[#78716c]">
            <WifiOff size={13} /> No devices paired yet.
          </div>
        ) : (
          <ul className="space-y-2">
            {peers.map((peer) => {
              const isBusy = busy === peer.peer_id;
              return (
                <li
                  key={peer.peer_id}
                  className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-white/5 bg-[#171615] px-3 py-2.5"
                >
                  <div className="min-w-0">
                    <div className="flex items-center gap-2">
                      <Wifi size={13} className="text-[#4ade80]" />
                      <span className="truncate text-[13px] text-[#f5f0ed]">
                        {peer.hostname || peer.peer_id.slice(0, 8)}
                      </span>
                      <span className="font-mono text-[10px] text-[#78716c]">
                        {peer.host ? `${peer.host}:${peer.port ?? 8269}` : 'no address'}
                      </span>
                    </div>
                    <p className="mt-0.5 text-[11px] text-[#78716c]">
                      {peer.last_sync_summary
                        ? `${peer.last_sync_summary} · ${when(peer.last_sync_at)}`
                        : 'Never synced'}
                    </p>
                  </div>
                  <div className="flex items-center gap-2">
                    <button
                      type="button"
                      onClick={() => void syncNow(peer)}
                      disabled={isBusy}
                      className="inline-flex items-center gap-1.5 rounded-lg border border-[rgba(255,255,255,0.06)] bg-[#211f1e] px-3 py-1.5 text-xs font-mono text-[#f5f0ed] transition hover:border-[#e5a93c] disabled:opacity-50"
                    >
                      {isBusy ? <Loader2 size={12} className="animate-spin" /> : <RefreshCw size={12} />}
                      Sync now
                    </button>
                    <button
                      type="button"
                      onClick={() => void forget(peer)}
                      disabled={isBusy}
                      title="Forget this device"
                      className="rounded-lg border border-[rgba(255,255,255,0.06)] bg-[#211f1e] p-1.5 text-[#78716c] transition hover:border-[#f87171] hover:text-[#f87171] disabled:opacity-50"
                    >
                      <Trash2 size={12} />
                    </button>
                  </div>
                </li>
              );
            })}
          </ul>
        )}
      </div>

      <div className="p-5 rounded-2xl bg-[#211f1e] border border-white/5">
        <div className="flex items-center gap-2 mb-1">
          <KeyRound size={15} className="text-[#a8a29e]" />
          <h3 className="font-serif text-lg text-[#f5f0ed]">Pairing PIN</h3>
        </div>
        <p className="mb-4 text-[12px] leading-relaxed text-[#a8a29e]">
          Two Prism instances on the same network only talk to each other when they share this
          PIN. It grants access to the sync endpoints only, never to your library, and it stays
          on your own machines.
        </p>
        <div className="flex flex-wrap items-end gap-2">
          <label className="block">
            <span className="mb-1 block font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
              {pinSet ? 'Replace PIN' : 'Set PIN'}
            </span>
            <input
              value={pin}
              onChange={(e) => {
                setPin(e.target.value);
                setPinSaved(false);
              }}
              placeholder={pinSet ? '••••••••' : 'At least 6 characters'}
              className="w-56 rounded-lg border border-white/10 bg-[#171615] px-3 py-2 text-sm text-[#f5f0ed] placeholder:text-[#4b4745] focus:border-[#e5a93c] focus:outline-none"
            />
          </label>
          <button
            type="button"
            onClick={randomPin}
            className="inline-flex items-center gap-1.5 rounded-lg border border-[rgba(255,255,255,0.06)] bg-[#171615] px-3 py-2 text-xs font-mono text-[#f5f0ed] transition hover:border-[#e5a93c]"
          >
            <Shuffle size={12} /> Generate
          </button>
          <button
            type="button"
            onClick={() => void savePin()}
            disabled={busy === 'pin' || pin.trim().length < 6}
            className="inline-flex items-center gap-1.5 rounded-lg bg-[#e5a93c] px-4 py-2 text-xs font-bold text-[#1c1b19] transition hover:bg-[#f0bb55] disabled:opacity-50"
          >
            {busy === 'pin' ? <Loader2 size={12} className="animate-spin" /> : <KeyRound size={12} />}
            Save PIN
          </button>
          {pinSet && !pin ? (
            <span className="text-[11px] text-[#4ade80]">A PIN is set on this machine.</span>
          ) : null}
          {pinSaved ? <span className="text-[11px] text-[#4ade80]">PIN saved.</span> : null}
        </div>
      </div>

      <div className="p-5 rounded-2xl bg-[#211f1e] border border-white/5">
        <div className="flex items-center gap-2 mb-1">
          <Plus size={15} className="text-[#a8a29e]" />
          <h3 className="font-serif text-lg text-[#f5f0ed]">Add a device</h3>
        </div>
        <p className="mb-4 text-[12px] leading-relaxed text-[#a8a29e]">
          Enter the address of the other Prism on your network. Both machines need the same
          pairing PIN (Settings → Advanced) and the same port.
        </p>
        <div className="flex flex-wrap items-end gap-2">
          <label className="block">
            <span className="mb-1 block font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
              Address
            </span>
            <input
              value={host}
              onChange={(e) => setHost(e.target.value)}
              placeholder="192.168.1.20"
              className="w-44 rounded-lg border border-white/10 bg-[#171615] px-3 py-2 text-sm text-[#f5f0ed] placeholder:text-[#4b4745] focus:border-[#e5a93c] focus:outline-none"
            />
          </label>
          <label className="block">
            <span className="mb-1 block font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
              Port
            </span>
            <input
              value={port}
              onChange={(e) => setPort(e.target.value)}
              inputMode="numeric"
              className="w-24 rounded-lg border border-white/10 bg-[#171615] px-3 py-2 text-sm text-[#f5f0ed] focus:border-[#e5a93c] focus:outline-none"
            />
          </label>
          <label className="block">
            <span className="mb-1 block font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
              Name (optional)
            </span>
            <input
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="Studio laptop"
              className="w-48 rounded-lg border border-white/10 bg-[#171615] px-3 py-2 text-sm text-[#f5f0ed] placeholder:text-[#4b4745] focus:border-[#e5a93c] focus:outline-none"
            />
          </label>
          <button
            type="button"
            onClick={() => void addPeer()}
            disabled={busy === 'add'}
            className="inline-flex items-center gap-1.5 rounded-lg bg-[#e5a93c] px-4 py-2 text-xs font-bold text-[#1c1b19] transition hover:bg-[#f0bb55] disabled:opacity-50"
          >
            {busy === 'add' ? <Loader2 size={12} className="animate-spin" /> : <Plus size={12} />}
            Pair device
          </button>
        </div>

        {error ? (
          <p className="mt-3 rounded-lg border border-[rgba(248,113,113,0.25)] bg-[rgba(248,113,113,0.08)] px-3 py-2 text-[12px] text-[#fca5a5]">
            {error}
          </p>
        ) : null}
        {result ? (
          <p className="mt-3 rounded-lg border border-white/5 bg-[#171615] px-3 py-2 text-[12px] text-[#a8a29e]">
            {result}
          </p>
        ) : null}
      </div>
    </div>
  );
};
