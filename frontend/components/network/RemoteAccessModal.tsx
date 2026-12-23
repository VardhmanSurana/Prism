import React, { useState } from 'react';
import { Globe, Lock, X } from 'lucide-react';
import {
  clearRelayClientConfig,
  loadRelayClientConfig,
  parseRelayPairingLink,
  saveRelayClientConfig,
  testRelayClient,
  type RelayClientConfig,
} from '@/services/relayClient';
import { syncRelayServiceWorker } from '@/services/relayServiceWorker';

interface Props {
  open: boolean;
  onClose: () => void;
  onConnected?: () => void;
}

/** Connect this browser/desktop to a home Prism server through an encrypted relay. */
export const RemoteAccessModal: React.FC<Props> = ({ open, onClose, onConnected }) => {
  const existing = loadRelayClientConfig();
  const [pairingLink, setPairingLink] = useState('');
  const [url, setUrl] = useState(existing?.url || 'wss://relay.example.com');
  const [token, setToken] = useState(existing?.token || '');
  const [secret, setSecret] = useState(existing?.secret || '');
  const [device, setDevice] = useState(existing?.device || 'prism');
  const [homeOrigin, setHomeOrigin] = useState(existing?.homeOrigin || 'http://127.0.0.1:8269');
  const [status, setStatus] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [connected, setConnected] = useState(!!existing);

  if (!open) return null;

  const applyPairingLink = () => {
    try {
      const cfg = parseRelayPairingLink(pairingLink);
      setUrl(cfg.url);
      setToken(cfg.token);
      setSecret(cfg.secret);
      setDevice(cfg.device);
      if (cfg.homeOrigin) setHomeOrigin(cfg.homeOrigin);
      setStatus('Pairing link loaded. Click Connect to verify.');
    } catch (e) {
      setStatus(e instanceof Error ? e.message : 'Invalid pairing link');
    }
  };

  const connect = async () => {
    setBusy(true);
    setStatus(null);
    const config: RelayClientConfig = {
      url: url.trim().replace(/\/+$/, ''),
      token: token.trim(),
      secret: secret.trim(),
      device: device.trim() || 'prism',
      homeOrigin: homeOrigin.trim().replace(/\/+$/, ''),
    };
    if (!/^wss?:\/\//i.test(config.url)) {
      setStatus('Relay URL must start with ws:// or wss://');
      setBusy(false);
      return;
    }
    const result = await testRelayClient(config);
    if (result.ok) {
      saveRelayClientConfig(config);
      await syncRelayServiceWorker(config);
      setConnected(true);
      onConnected?.();
    }
    setStatus(result.message);
    setBusy(false);
  };

  const disconnect = async () => {
    clearRelayClientConfig();
    await syncRelayServiceWorker(null);
    setConnected(false);
    setStatus('Disconnected from the relay. Back to direct/LAN access.');
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4">
      <div className="w-full max-w-lg rounded-2xl bg-[#1c1a19] border border-white/10 p-6 space-y-4 text-[#f5f0ed]">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2 text-sm font-semibold">
            <Globe size={16} className="text-[#e5a93c]" />
            <span>Remote access via encrypted relay</span>
          </div>
          <button onClick={onClose} aria-label="Close" className="text-gray-400 hover:text-white">
            <X size={16} />
          </button>
        </div>

        <p className="text-xs text-[#a8a29e] leading-relaxed">
          Paste the pairing link generated in Settings → Advanced on your home server. Requests and
          media travel end-to-end encrypted (AES-256-GCM); the relay never sees your photos or
          session tokens.
        </p>

        <div className="space-y-1">
          <label className="block font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
            Pairing link
          </label>
          <div className="flex gap-2">
            <input
              type="text"
              value={pairingLink}
              onChange={(e) => setPairingLink(e.target.value)}
              placeholder="prism-relay://connect?url=…"
              className="flex-1 bg-[#171615] border border-white/10 rounded-lg px-3 py-2 text-xs"
            />
            <button
              onClick={applyPairingLink}
              className="px-3 py-2 rounded-lg bg-white/10 hover:bg-white/20 text-xs"
            >
              Load
            </button>
          </div>
        </div>

        <div className="grid gap-3 sm:grid-cols-2">
          <label className="block space-y-1">
            <span className="font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
              Relay URL
            </span>
            <input
              type="text"
              value={url}
              onChange={(e) => setUrl(e.target.value)}
              className="w-full bg-[#171615] border border-white/10 rounded-lg px-3 py-2 text-xs"
            />
          </label>
          <label className="block space-y-1">
            <span className="font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
              Device id
            </span>
            <input
              type="text"
              value={device}
              onChange={(e) => setDevice(e.target.value)}
              className="w-full bg-[#171615] border border-white/10 rounded-lg px-3 py-2 text-xs"
            />
          </label>
          <label className="block space-y-1">
            <span className="font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
              Relay token
            </span>
            <input
              type="password"
              autoComplete="off"
              value={token}
              onChange={(e) => setToken(e.target.value)}
              className="w-full bg-[#171615] border border-white/10 rounded-lg px-3 py-2 text-xs"
            />
          </label>
          <label className="block space-y-1">
            <span className="font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
              E2E secret
            </span>
            <input
              type="password"
              autoComplete="off"
              value={secret}
              onChange={(e) => setSecret(e.target.value)}
              className="w-full bg-[#171615] border border-white/10 rounded-lg px-3 py-2 text-xs"
            />
          </label>
          <label className="block space-y-1 sm:col-span-2">
            <span className="font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
              Home server origin (for thumbnails & video)
            </span>
            <input
              type="text"
              value={homeOrigin}
              onChange={(e) => setHomeOrigin(e.target.value)}
              className="w-full bg-[#171615] border border-white/10 rounded-lg px-3 py-2 text-xs"
            />
          </label>
        </div>

        <div className="flex items-center gap-2 pt-1">
          <button
            disabled={busy}
            onClick={connect}
            className="px-4 py-2 rounded-xl bg-[#e5a93c] text-black text-xs font-semibold hover:brightness-110 disabled:opacity-50"
          >
            {busy ? 'Verifying…' : 'Connect'}
          </button>
          {connected && (
            <button
              onClick={disconnect}
              className="px-4 py-2 rounded-xl bg-white/10 hover:bg-white/20 text-xs"
            >
              Disconnect
            </button>
          )}
          <span className="ml-auto flex items-center gap-1 text-[10px] text-[#78716c]">
            <Lock size={11} /> E2E encrypted
          </span>
        </div>

        {status && (
          <div className="rounded-lg bg-[#171615] border border-white/5 px-3 py-2 text-xs text-[#a8a29e]">
            {status}
          </div>
        )}
      </div>
    </div>
  );
};

export default RemoteAccessModal;
