import { useCallback, useEffect, useState } from 'react';
import { AnimatePresence, motion } from 'framer-motion';
import QRCode from 'qrcode';
import { X } from 'lucide-react';
import { API_BASE } from '@/constants';

interface RelayPairingModalProps {
  open: boolean;
  onClose: () => void;
}

interface PairingPayload {
  link: string;
  device: string;
  relay_url: string;
  warning?: string;
}

/**
 * Shows the relay pairing link as a QR code.
 *
 * The link carries the relay URL, the relay token and the end-to-end
 * secret. The phone scans it, stores the secret in the OS keychain and
 * talks to the home server through an encrypted tunnel; the relay never
 * receives the secret itself.
 */
export function RelayPairingModal({ open, onClose }: RelayPairingModalProps) {
  const [payload, setPayload] = useState<PairingPayload | null>(null);
  const [qrDataUrl, setQrDataUrl] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

  const load = useCallback(async () => {
    setError(null);
    setCopied(false);
    try {
      const res = await fetch(`${API_BASE}/api/v1/settings/relay/pairing-link`);
      const data = await res.json().catch(() => null);
      if (!res.ok || !data?.link) {
        setError(data?.error || `Could not create the pairing link (HTTP ${res.status}).`);
        setPayload(null);
        setQrDataUrl(null);
        return;
      }
      setPayload(data as PairingPayload);
      const url = await QRCode.toDataURL(data.link, { width: 260, margin: 1 });
      setQrDataUrl(url);
    } catch (e) {
      setError(`Could not reach the server: ${e instanceof Error ? e.message : String(e)}`);
      setPayload(null);
      setQrDataUrl(null);
    }
  }, []);

  useEffect(() => {
    if (open) void load();
  }, [open, load]);

  const copy = useCallback(async () => {
    if (!payload?.link) return;
    await navigator.clipboard.writeText(payload.link);
    setCopied(true);
  }, [payload]);

  return (
    <AnimatePresence>
      {open ? (
        <motion.div
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          className="fixed inset-0 z-[120] flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
          onClick={onClose}
        >
          <motion.div
            initial={{ scale: 0.96, y: 12 }}
            animate={{ scale: 1, y: 0 }}
            exit={{ scale: 0.96, y: 12 }}
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-md rounded-2xl border border-[rgba(255,255,255,0.08)] bg-[#1c1b19] p-5 shadow-2xl"
          >
            <div className="mb-4 flex items-start justify-between gap-4">
              <div>
                <h3 className="text-sm font-semibold text-[#f5f0ed]">Pair a phone or browser</h3>
                <p className="mt-1 text-[11px] text-[#a8a29e]">
                  Scan this in the Prism app on the other device, or paste the link.
                </p>
              </div>
              <button
                type="button"
                onClick={onClose}
                className="rounded-lg p-1 text-[#78716c] transition hover:bg-[#171615] hover:text-[#f5f0ed]"
                aria-label="Close"
              >
                <X size={16} />
              </button>
            </div>

            {error ? (
              <div className="rounded-lg border border-[rgba(248,113,113,0.25)] bg-[rgba(248,113,113,0.08)] px-3 py-2 text-xs text-[#fca5a5]">
                {error}
              </div>
            ) : null}

            <div className="flex flex-col items-center gap-3">
              {qrDataUrl ? (
                <img
                  src={qrDataUrl}
                  alt="Relay pairing QR code"
                  className="h-[260px] w-[260px] rounded-xl bg-white p-2"
                />
              ) : (
                <div className="flex h-[260px] w-[260px] items-center justify-center rounded-xl bg-[#171615] text-[11px] text-[#78716c]">
                  {error ? 'No pairing code' : 'Generating…'}
                </div>
              )}

              {payload ? (
                <div className="w-full space-y-2">
                  <div className="rounded-lg border border-[rgba(255,255,255,0.06)] bg-[#171615] px-3 py-2">
                    <p className="font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
                      Pairing link
                    </p>
                    <p className="mt-1 break-all font-mono text-[10px] leading-4 text-[#a8a29e]">
                      {payload.link}
                    </p>
                  </div>
                  <div className="flex items-center justify-between gap-3">
                    <span className="text-[11px] text-[#78716c]">
                      Device <span className="font-mono text-[#a8a29e]">{payload.device}</span> via{' '}
                      <span className="font-mono text-[#a8a29e]">{payload.relay_url}</span>
                    </span>
                    <button
                      type="button"
                      onClick={() => void copy()}
                      className="inline-flex items-center gap-1.5 rounded-lg border border-[rgba(255,255,255,0.06)] bg-[#171615] px-3 py-1.5 text-xs font-mono text-[#f5f0ed] transition hover:border-[#e5a93c]"
                    >
                      {copied ? 'Copied' : 'Copy link'}
                    </button>
                  </div>
                  <p className="text-[10px] leading-4 text-[#78716c]">
                    {payload.warning ??
                      'Keep this link private: it contains the relay token and E2E secret.'}
                  </p>
                </div>
              ) : null}
            </div>
          </motion.div>
        </motion.div>
      ) : null}
    </AnimatePresence>
  );
}
