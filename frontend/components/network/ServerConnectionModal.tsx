import React, { useState, useEffect } from 'react';
import { motion, AnimatePresence } from 'framer-motion';
import {
  Laptop,
  Server,
  Radio,
  Wifi,
  CheckCircle2,
  X,
  RefreshCw,
  HardDrive,
  Smartphone,
  Upload
} from 'lucide-react';
import { getApiBase, setApiBase } from '@/constants';
import RemoteAccessModal from './RemoteAccessModal';
import { clearCredentials } from '@/services/authTokens';
import { getOrCreatePeerId, useMobileStore } from '@/store/mobileStore';
import { openWebFileObjectsDialog } from '@/platform';

interface DiscoveredPeer {
  peer_id: string;
  hostname: string;
  device_type: string;
  ip: string;
  port: number;
  version: string;
  last_seen_secs_ago: number;
}

export interface ServerConnectionModalProps {
  isOpen: boolean;
  onClose: () => void;
}

export const ServerConnectionModal: React.FC<ServerConnectionModalProps> = ({ isOpen, onClose }) => {
  const currentUrl = getApiBase();
  const isDefaultLocal =
    currentUrl.includes('127.0.0.1') || currentUrl.includes('localhost') || currentUrl === '';

  const [selectedMode, setSelectedMode] = useState<'local' | 'remote'>(
    isDefaultLocal ? 'local' : 'remote'
  );
  const [remoteUrl, setRemoteUrl] = useState(isDefaultLocal ? '' : currentUrl);
  const [nearbyPeers, setNearbyPeers] = useState<DiscoveredPeer[]>([]);
  const [isScanning, setIsScanning] = useState(false);
  const [statusMessage, setStatusMessage] = useState<string | null>(null);
  const [relayModalOpen, setRelayModalOpen] = useState(false);

  /** Human-readable name for this device in the server's peer list. */
  const deviceHostname = () => {
    if (typeof navigator === 'undefined') return 'mobile';
    const platform = /Android/i.test(navigator.userAgent)
      ? 'Android'
      : /iPhone|iPad/i.test(navigator.userAgent)
        ? 'iOS'
        : 'device';
    return `Prism ${platform}`;
  };

  const {
    pairingPin,
    autoBackupEnabled,
    backupOnWifiOnly,
    backupVideos,
    backupStatus,
    backupProgress,
    pendingCount,
    lastBackupAt,
    setAutoBackupEnabled,
    setBackupOnWifiOnly,
    setBackupVideos,
    backupFiles,
  } = useMobileStore();

  // Scan for nearby LAN peers
  const scanPeers = async () => {
    setIsScanning(true);
    try {
      const res = await fetch(`${currentUrl}/api/v1/lan/nearby`);
      if (res.ok) {
        const data = await res.json();
        setNearbyPeers(data.peers || []);
      }
    } catch (e) {
      console.warn('Could not scan for LAN peers:', e);
    } finally {
      setIsScanning(false);
    }
  };

  useEffect(() => {
    if (isOpen) {
      scanPeers();
    }
  }, [isOpen]);

  const handleApplyLocal = () => {
    const localUrl = 'http://127.0.0.1:8269';
    const switched = localUrl !== currentUrl;
    setApiBase(localUrl);
    // Another server signed these credentials; they are not valid there and
    // would only make the first requests look like a stale sign-in.
    if (switched) clearCredentials();
    useMobileStore.getState().setServerUrl(localUrl);
    useMobileStore.getState().setPaired(false);
    setStatusMessage('Switched to local device instance. Reloading...');
    setTimeout(() => {
      window.location.reload();
    }, 600);
  };

  /**
   * Pair with a remote Prism server, then connect to it.
   *
   * The backend records this device as a peer in `POST /api/v1/lan/pair/request`
   * (and checks the PIN against its `lan_sync_pin` setting), so "paired" is only
   * set once the server accepted the request. Merely typing a URL used to mark
   * the device paired, which made the backup screen look ready against a server
   * that had never heard of it.
   */
  const handleApplyRemote = async (targetUrl: string) => {
    const clean = targetUrl.trim().replace(/\/+$/, '');
    if (!clean) return;
    setStatusMessage(`Pairing with ${clean}...`);
    try {
      const res = await fetch(`${clean}/api/v1/lan/pair/request`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          peer_id: getOrCreatePeerId(),
          hostname: deviceHostname(),
          pin: pairingPin,
          device_type: 'mobile',
        }),
      });
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const data = await res.json();
      if (data?.accepted === false) {
        setStatusMessage(`Pairing refused: ${data.error || 'check the PIN on the server'}`);
        return;
      }
    } catch (e) {
      setStatusMessage(
        `Could not pair with ${clean} (${e instanceof Error ? e.message : String(e)}). Check the address and PIN.`
      );
      return;
    }
    setApiBase(clean);
    if (clean !== currentUrl) clearCredentials();
    useMobileStore.getState().setServerUrl(clean);
    useMobileStore.getState().setPaired(true);
    setStatusMessage(`Paired with ${clean}. Reloading...`);
    setTimeout(() => {
      window.location.reload();
    }, 600);
  };

  const handlePairClick = () => {
    void handleApplyRemote(remoteUrl);
  };

  const handleBackupNow = async () => {
    const files = await openWebFileObjectsDialog({
      multiple: true,
      accept: backupVideos ? 'image/*,video/*' : 'image/*',
    });
    if (!files || files.length === 0) return;

    const result = await backupFiles(files);
    if (result.failed === 0) {
      setStatusMessage(
        `Backed up ${result.uploaded} item${result.uploaded === 1 ? '' : 's'} to Prism server.`
      );
    } else {
      setStatusMessage(
        `Backup finished: ${result.uploaded} uploaded, ${result.failed} failed.`
      );
    }
  };

  if (!isOpen) return null;

  return (
    <>
    <AnimatePresence>
      <div className="fixed inset-0 z-50 flex items-center justify-center p-4">
        {/* Backdrop */}
        <motion.div
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          onClick={onClose}
          className="fixed inset-0 bg-black/70 backdrop-blur-md"
        />

        {/* Modal Dialog */}
        <motion.div
          initial={{ opacity: 0, scale: 0.95, y: 15 }}
          animate={{ opacity: 1, scale: 1, y: 0 }}
          exit={{ opacity: 0, scale: 0.95, y: 15 }}
          className="relative w-full max-w-lg max-h-[90vh] overflow-y-auto rounded-3xl bg-[#14171D] border border-white/10 shadow-2xl p-7 text-white z-10"
        >
          {/* Header */}
          <div className="flex items-start justify-between mb-6">
            <div className="flex items-center gap-3">
              <div className="w-11 h-11 rounded-2xl bg-primary/10 border border-primary/20 flex items-center justify-center text-primary">
                <Wifi size={22} />
              </div>
              <div>
                <h3 className="text-lg font-bold text-white">Prism Connection & Library</h3>
                <p className="text-xs text-gray-400 mt-0.5">
                  Seamlessly connect to this device or a remote LAN server
                </p>
              </div>
            </div>
            <button
              onClick={onClose}
              className="p-2 text-gray-400 hover:text-white rounded-full hover:bg-white/5 transition-colors"
            >
              <X size={18} />
            </button>
          </div>

          {/* Mode Selector Tabs */}
          <div className="grid grid-cols-2 gap-3 mb-6">
            <button
              onClick={() => setSelectedMode('local')}
              className={`p-4 rounded-2xl border text-left transition-all ${
                selectedMode === 'local'
                  ? 'bg-primary/10 border-primary/40 ring-1 ring-primary/40'
                  : 'bg-white/[0.02] border-white/5 hover:border-white/10'
              }`}
            >
              <div className="flex items-center justify-between mb-2">
                <Laptop size={20} className={selectedMode === 'local' ? 'text-primary' : 'text-gray-400'} />
                {isDefaultLocal && (
                  <span className="px-2 py-0.5 rounded-full bg-emerald-500/10 text-emerald-400 text-[10px] font-semibold">
                    Active
                  </span>
                )}
              </div>
              <div className="text-sm font-semibold text-white">Use This Device</div>
              <div className="text-[11px] text-gray-400 mt-0.5">
                Zero-config bundled backend on this machine
              </div>
            </button>

            <button
              onClick={() => setSelectedMode('remote')}
              className={`p-4 rounded-2xl border text-left transition-all ${
                selectedMode === 'remote'
                  ? 'bg-primary/10 border-primary/40 ring-1 ring-primary/40'
                  : 'bg-white/[0.02] border-white/5 hover:border-white/10'
              }`}
            >
              <div className="flex items-center justify-between mb-2">
                <Server size={20} className={selectedMode === 'remote' ? 'text-primary' : 'text-gray-400'} />
                {!isDefaultLocal && (
                  <span className="px-2 py-0.5 rounded-full bg-emerald-500/10 text-emerald-400 text-[10px] font-semibold">
                    Active
                  </span>
                )}
              </div>
              <div className="text-sm font-semibold text-white">Connect to my Prism</div>
              <div className="text-[11px] text-gray-400 mt-0.5">
                Pair with a NAS or remote server over LAN
              </div>
            </button>
          </div>

          {/* Content Area */}
          {selectedMode === 'local' ? (
            <div className="space-y-4 mb-6">
              <div className="p-4 rounded-2xl bg-white/[0.02] border border-white/5 space-y-2">
                <div className="flex items-center gap-2 text-xs font-semibold text-white">
                  <HardDrive size={15} className="text-primary" />
                  <span>Local Storage & Compute</span>
                </div>
                <p className="text-xs text-gray-300 leading-relaxed">
                  Prism runs entirely in-process on this machine. Photos are saved in your local
                  directory, and AI features utilize your device CPU/GPU.
                </p>
              </div>

              {!isDefaultLocal && (
                <button
                  onClick={handleApplyLocal}
                  className="w-full py-2.5 rounded-xl bg-primary text-white text-xs font-semibold hover:bg-primary/90 transition-colors shadow-lg shadow-primary/20"
                >
                  Switch to This Device
                </button>
              )}
            </div>
          ) : (
            <div className="space-y-4 mb-6">
              {/* Discovered LAN Peers */}
              <div>
                <div className="flex items-center justify-between mb-2">
                  <span className="text-xs font-medium text-gray-300">Discovered LAN Servers</span>
                  <button
                    onClick={scanPeers}
                    disabled={isScanning}
                    className="flex items-center gap-1 text-[11px] text-primary hover:underline"
                  >
                    <RefreshCw size={11} className={isScanning ? 'animate-spin' : ''} />
                    <span>Scan</span>
                  </button>
                </div>

                {nearbyPeers.length === 0 ? (
                  <div className="p-3.5 rounded-xl bg-white/[0.02] border border-white/5 text-center text-xs text-gray-500">
                    {isScanning ? 'Searching for Prism instances on your Wi-Fi...' : 'No other Prism servers found on the subnet.'}
                  </div>
                ) : (
                  <div className="space-y-1.5 max-h-36 overflow-y-auto">
                    {nearbyPeers.map((peer) => {
                      const peerUrl = `http://${peer.ip}:${peer.port}`;
                      const isCurrent = currentUrl === peerUrl;
                      return (
                        <div
                          key={peer.peer_id}
                          className="flex items-center justify-between p-2.5 rounded-xl bg-white/[0.03] border border-white/5 hover:border-white/10"
                        >
                          <div className="flex items-center gap-2.5">
                            <Radio size={15} className="text-emerald-400" />
                            <div>
                              <div className="text-xs font-medium text-white">{peer.hostname}</div>
                              <div className="text-[10px] text-gray-400">{peerUrl}</div>
                            </div>
                          </div>

                          {isCurrent ? (
                            <span className="flex items-center gap-1 text-[11px] text-emerald-400 font-medium">
                              <CheckCircle2 size={13} />
                              <span>Connected</span>
                            </span>
                          ) : (
                            <button
                              onClick={() => handleApplyRemote(peerUrl)}
                              className="px-3 py-1 rounded-lg bg-primary/20 text-primary hover:bg-primary/30 text-xs font-medium transition-colors"
                            >
                              Connect
                            </button>
                          )}
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>

              {/* Manual URL Input */}
              <div className="pt-2 border-t border-white/5">
                <label className="block text-xs font-medium text-gray-300 mb-1.5">
                  Custom Server Address
                </label>
                <div className="flex gap-2">
                  <input
                    type="text"
                    value={remoteUrl}
                    onChange={(e) => setRemoteUrl(e.target.value)}
                    placeholder="http://192.168.1.100:8269"
                    className="flex-1 px-3.5 py-2 rounded-xl bg-black/40 border border-white/10 text-xs text-white placeholder-gray-500 focus:outline-none focus:border-primary"
                  />
                  <button
                    onClick={handlePairClick}
                    className="px-4 py-2 rounded-xl bg-white/10 hover:bg-white/20 text-white text-xs font-medium transition-colors"
                  >
                    Pair
                  </button>
                </div>
                <div className="flex gap-2 mt-2">
                  <input
                    type="text"
                    inputMode="numeric"
                    value={pairingPin}
                    onChange={(e) => useMobileStore.setState({ pairingPin: e.target.value })}
                    placeholder="Pairing PIN shown on the server"
                    className="flex-1 px-3.5 py-2 rounded-xl bg-black/40 border border-white/10 text-xs text-white placeholder-gray-500 focus:outline-none focus:border-primary"
                  />
                </div>
              </div>

              {/* Encrypted WAN relay */}
              <div className="pt-2 border-t border-white/5 flex items-center justify-between gap-3">
                <div className="text-[11px] text-gray-400 leading-relaxed">
                  Off your LAN? Connect through an end-to-end encrypted Prism relay with a pairing
                  link from the home server.
                </div>
                <button
                  type="button"
                  onClick={() => setRelayModalOpen(true)}
                  className="shrink-0 px-3 py-2 rounded-xl bg-[#e5a93c]/20 text-[#e5a93c] text-xs font-medium hover:bg-[#e5a93c]/30"
                >
                  Relay
                </button>
              </div>

              {/* Data sovereignty hint */}
              <div className="text-[11px] text-gray-400 leading-relaxed">
                When connected to a remote Prism, your local browser directly accesses the NAS/server
                database. Uploads stream over your high-speed LAN without hitting the cloud.
              </div>
            </div>
          )}

          {/* Mobile Camera Roll Backup Section */}
          <div className="p-4 rounded-2xl bg-white/[0.02] border border-white/5 space-y-3.5 mb-6">
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-2 text-xs font-semibold text-white">
                <Smartphone size={15} className="text-primary" />
                <span>Mobile Camera Roll Backup</span>
              </div>
              {lastBackupAt && (
                <span className="text-[10px] text-gray-400">
                  Last backup: {new Date(lastBackupAt).toLocaleString()}
                </span>
              )}
            </div>

            <div className="space-y-2.5">
              <label className="flex items-center justify-between text-xs text-gray-300 cursor-pointer">
                <span>Enable Camera Roll Auto-Backup</span>
                <input
                  type="checkbox"
                  checked={autoBackupEnabled}
                  onChange={(e) => setAutoBackupEnabled(e.target.checked)}
                  className="rounded border-white/20 bg-black/40 text-primary focus:ring-primary"
                />
              </label>

              <label className="flex items-center justify-between text-xs text-gray-300 cursor-pointer">
                <span>Backup on Wi-Fi / LAN Only</span>
                <input
                  type="checkbox"
                  checked={backupOnWifiOnly}
                  onChange={(e) => setBackupOnWifiOnly(e.target.checked)}
                  className="rounded border-white/20 bg-black/40 text-primary focus:ring-primary"
                />
              </label>

              <label className="flex items-center justify-between text-xs text-gray-300 cursor-pointer">
                <span>Include Videos in Backup</span>
                <input
                  type="checkbox"
                  checked={backupVideos}
                  onChange={(e) => setBackupVideos(e.target.checked)}
                  className="rounded border-white/20 bg-black/40 text-primary focus:ring-primary"
                />
              </label>
            </div>

            {backupStatus === 'backing_up' && (
              <div className="space-y-1.5">
                <div className="flex items-center justify-between text-[11px] text-gray-300">
                  <span>Backing up camera roll... ({pendingCount} remaining)</span>
                  <span>{backupProgress}%</span>
                </div>
                <div className="w-full h-1.5 rounded-full bg-white/10 overflow-hidden">
                  <div
                    className="h-full bg-primary transition-all duration-200"
                    style={{ width: `${backupProgress}%` }}
                  />
                </div>
              </div>
            )}

            <button
              type="button"
              onClick={handleBackupNow}
              disabled={backupStatus === 'backing_up'}
              className="w-full py-2.5 rounded-xl bg-primary/20 hover:bg-primary/30 disabled:opacity-50 text-primary text-xs font-semibold flex items-center justify-center gap-2 transition-colors"
            >
              <Upload size={14} />
              <span>
                {backupStatus === 'backing_up'
                  ? `Backing up (${backupProgress}%)...`
                  : 'Backup Photos Now'}
              </span>
            </button>
          </div>

          {statusMessage && (
            <div className="p-3 rounded-xl bg-primary/10 border border-primary/20 text-primary text-xs text-center font-medium mb-4">
              {statusMessage}
            </div>
          )}

          {/* Footer */}
          <div className="flex justify-end pt-2">
            <button
              onClick={onClose}
              className="px-4 py-2 text-xs font-medium text-gray-400 hover:text-white rounded-xl hover:bg-white/5 transition-colors"
            >
              Done
            </button>
          </div>
        </motion.div>
      </div>
    </AnimatePresence>
    <RemoteAccessModal open={relayModalOpen} onClose={() => setRelayModalOpen(false)} />
    </>
  );
};

/**
 * ServerConnectionPill - Compact indicator button in the header.
 */
export const ServerConnectionPill: React.FC = () => {
  const [isModalOpen, setIsModalOpen] = useState(false);
  const currentUrl = getApiBase();
  const isDefaultLocal =
    currentUrl.includes('127.0.0.1') || currentUrl.includes('localhost') || currentUrl === '';

  const label = isDefaultLocal
    ? 'Local'
    : currentUrl.replace(/^https?:\/\//, '').replace(/:8269$/, '');

  return (
    <>
      <button
        onClick={() => setIsModalOpen(true)}
        className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-full bg-white/[0.04] hover:bg-white/[0.08] border border-white/5 hover:border-white/10 text-xs text-gray-300 hover:text-white transition-all cursor-pointer"
        title="Server & Library Connection"
      >
        <span className="w-2 h-2 rounded-full bg-emerald-400 shadow-sm" />
        <span className="text-[11px] font-medium truncate max-w-[110px]">{label}</span>
      </button>

      <ServerConnectionModal isOpen={isModalOpen} onClose={() => setIsModalOpen(false)} />
    </>
  );
};
