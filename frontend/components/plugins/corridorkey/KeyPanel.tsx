/**
 * KeyPanel — CorridorKey neural keying controls for the selected NLE clip.
 *
 * The Python engine is installed at runtime (never bundled) and all work is
 * delegated to the backend job registry; this panel only drives the job and
 * persists the resulting matte/foreground paths on `Clip.keyer`.
 */
import React from 'react';
import {
  AlertTriangle,
  Download,
  Eye,
  EyeOff,
  KeyRound,
  Loader2,
  MonitorX,
  RefreshCw,
  Sparkles,
  Square,
  Trash2,
} from 'lucide-react';
import { apiClient } from '@/services/apiClient';
import { useNLEStore } from '@/store/nleStore';
import { findSpineClip } from '@/store/nle/helpers';
import { usePlatform } from '@/hooks/usePlatform';
import type { KeyerBackground } from '@/types/nle';
import type { ClipKeyer, KeyerJob, KeyerRequest, KeyerRuntime, KeyerScreenColor } from './keyerTypes';

const DESPECKLE_SIZE = 400;

/**
 * KeyPanel - Renders the neural keyer controls.
 */
export const KeyPanel: React.FC = () => {
  const { isTauri } = usePlatform();

  const spine = useNLEStore((s) => s.spine);
  const selectedItem = useNLEStore((s) => s.selectedItem);
  const projectFps = useNLEStore((s) => s.projectFps);
  const pushHistory = useNLEStore((s) => s.pushHistory);
  const setClipKeyer = useNLEStore((s) => s.setClipKeyer);
  const setClipKeyerEnabled = useNLEStore((s) => s.setClipKeyerEnabled);
  const setClipKeyerBackground = useNLEStore((s) => s.setClipKeyerBackground);
  const projectAssets = useNLEStore((s) => s.projectAssets);

  const selectedClip = React.useMemo(
    () =>
      selectedItem?.lane === 'spine'
        ? findSpineClip(spine, selectedItem.id)
        : null,
    [spine, selectedItem],
  );

  const [runtime, setRuntime] = React.useState<KeyerRuntime | null>(null);
  const [runtimeError, setRuntimeError] = React.useState<string | null>(null);
  const [job, setJob] = React.useState<KeyerJob | null>(null);
  const [error, setError] = React.useState<string | null>(null);
  const [screenColor, setScreenColor] = React.useState<KeyerScreenColor>('auto');
  const [despill, setDespill] = React.useState(1);
  const [despeckle, setDespeckle] = React.useState(true);
  const pendingClipId = React.useRef<string | null>(null);

  const refreshRuntime = React.useCallback(async () => {
    setRuntimeError(null);
    try {
      const next = await apiClient.get<KeyerRuntime>('/api/v1/nle/keyer/runtime');
      setRuntime(next);
    } catch (e) {
      setRuntimeError(e instanceof Error ? e.message : String(e));
    }
  }, []);

  React.useEffect(() => {
    if (isTauri) void refreshRuntime();
  }, [isTauri, refreshRuntime]);

  React.useEffect(() => {
    const keyer = selectedClip?.keyer;
    if (keyer) {
      setScreenColor(keyer.screenColor);
      setDespill(keyer.despill);
      setDespeckle(keyer.despeckle);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedClip?.id]);

  // Poll the active job until it settles.
  React.useEffect(() => {
    if (!job || (job.status !== 'queued' && job.status !== 'processing')) return;
    let cancelled = false;
    const timer = setTimeout(async () => {
      try {
        const next = await apiClient.get<KeyerJob>(`/api/v1/nle/keyer/jobs/${job.id}`);
        if (cancelled) return;
        setJob(next);
        if (next.status === 'ready' && next.kind === 'install') {
          void refreshRuntime();
        }
        if (next.status === 'ready' && next.kind === 'key' && next.keyer) {
          const clipId = pendingClipId.current;
          if (clipId) {
            pushHistory();
            setClipKeyer(clipId, next.keyer);
            pendingClipId.current = null;
          }
        }
      } catch (e) {
        if (!cancelled) setError(e instanceof Error ? e.message : String(e));
      }
    }, 800);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [job, pushHistory, setClipKeyer, refreshRuntime]);

  const startInstall = async () => {
    setError(null);
    try {
      const next = await apiClient.post<KeyerJob>('/api/v1/nle/keyer/install', {});
      setJob(next);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const startKey = async () => {
    if (!selectedClip) return;
    setError(null);
    pendingClipId.current = selectedClip.id;
    const body: KeyerRequest = {
      sourcePath: selectedClip.sourcePath,
      inPoint: selectedClip.inPoint,
      outPoint: selectedClip.outPoint,
      fps: projectFps,
      screenColor,
      despill,
      despeckle,
      despeckleSize: DESPECKLE_SIZE,
      refinerScale: 1,
    };
    try {
      const next = await apiClient.post<KeyerJob>('/api/v1/nle/clips/key', body);
      setJob(next);
      if (next.status === 'ready' && next.keyer) {
        pushHistory();
        setClipKeyer(selectedClip.id, next.keyer);
        pendingClipId.current = null;
      }
    } catch (e) {
      pendingClipId.current = null;
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const cancelJob = async () => {
    if (!job) return;
    try {
      await apiClient.delete(`/api/v1/nle/clips/key/${job.id}`);
      setJob((prev) => (prev ? { ...prev, status: 'cancelled', stage: 'Cancelled' } : prev));
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const removeKeyer = () => {
    if (!selectedClip) return;
    pushHistory();
    setClipKeyer(selectedClip.id, null);
  };

  const toggleKeyer = () => {
    if (!selectedClip?.keyer) return;
    pushHistory();
    setClipKeyerEnabled(selectedClip.id, !selectedClip.keyer.enabled);
  };

  const setBackground = (background: KeyerBackground | undefined) => {
    if (!selectedClip?.keyer) return;
    pushHistory();
    setClipKeyerBackground(selectedClip.id, background);
  };

  const isBusy = job?.status === 'queued' || job?.status === 'processing';
  const keyer: ClipKeyer | undefined = selectedClip?.keyer;

  if (!isTauri) {
    // Backdrop editing works anywhere a keyed clip exists; only generating
    // a new key needs the desktop sidecar.
    if (selectedClip?.keyer) {
      return (
        <PanelShell>
          <div className="h-11 flex items-center px-3.5 border-b border-white/10 shrink-0">
            <span className="text-[#f5f0ed] text-xs font-semibold tracking-wider uppercase">Neural Key</span>
            <span className="ml-2 text-[10px] text-[#e5a93c] bg-[#e5a93c]/10 px-1.5 py-0.5 rounded-md border border-[#e5a93c]/20 font-medium">
              CorridorKey
            </span>
          </div>
          <div className="p-3.5 space-y-4">
            <Notice tone="muted">
              This clip already has a matte. Regenerating keys needs the desktop app.
            </Notice>
            <BackdropControls
              background={selectedClip.keyer.background}
              onChange={setBackground}
              imagePaths={projectAssets.filter((a) => a.type === 'image').map((a) => a.path)}
            />
          </div>
        </PanelShell>
      );
    }
    return (
      <PanelShell>
        <EmptyState
          icon={<MonitorX className="w-5 h-5 text-zinc-500" />}
          title="Desktop only"
          body="Neural keying runs in a local Python sidecar. Open this project in the Prism desktop app to use it."
        />
      </PanelShell>
    );
  }

  const runtimeReady = runtime?.installed === true;

  return (
    <PanelShell>
      <div className="h-11 flex items-center justify-between px-3.5 border-b border-white/10 shrink-0">
        <div className="flex items-center gap-2">
          <span className="text-[#f5f0ed] text-xs font-semibold tracking-wider uppercase">Neural Key</span>
          <span className="text-[10px] text-[#e5a93c] bg-[#e5a93c]/10 px-1.5 py-0.5 rounded-md border border-[#e5a93c]/20 font-medium">
            CorridorKey
          </span>
        </div>
        <button
          onClick={() => void refreshRuntime()}
          className="text-zinc-400 hover:text-white p-1.5 rounded-md hover:bg-white/5 transition-all cursor-pointer"
          title="Refresh engine status"
        >
          <RefreshCw className="w-3.5 h-3.5" />
        </button>
      </div>

      <div className="flex-1 overflow-y-auto">
        {runtimeError && <Notice tone="error">{runtimeError}</Notice>}
        {error && <Notice tone="error">{error}</Notice>}

        {!runtime && !runtimeError && (
          <div className="flex items-center gap-2 px-3.5 py-3 text-zinc-400 text-[11px]">
            <Loader2 className="w-3.5 h-3.5 animate-spin" />
            Checking engine…
          </div>
        )}

        {runtime && !runtimeReady && (
          <div className="p-3.5 space-y-3">
            <div className="rounded-lg border border-[#e5a93c]/25 bg-[#e5a93c]/5 p-3">
              <div className="flex items-center gap-2 text-[#e5a93c] text-[11px] font-semibold mb-1">
                <Download className="w-3.5 h-3.5" />
                Engine not installed
              </div>
              <p className="text-zinc-400 text-[11px] leading-relaxed">
                Prism installs the CorridorKey engine from its GitHub repository with{' '}
                <code className="text-zinc-300">uv</code> on first use. The checkout and model
                weights stay on this machine.
              </p>
              {!runtime.uvAvailable && (
                <p className="text-amber-400/90 text-[10px] mt-2 leading-relaxed">
                  `uv` was not found on PATH. Install uv (https://docs.astral.sh/uv/) and refresh.
                </p>
              )}
              {runtime.detail && (
                <p className="text-zinc-500 text-[10px] mt-2 leading-relaxed">{runtime.detail}</p>
              )}
            </div>
            <button
              onClick={() => void startInstall()}
              disabled={isBusy || !runtime.uvAvailable || !runtime.platformSupported}
              className="w-full flex items-center justify-center gap-2 bg-[#e5a93c] hover:bg-[#d4982f] disabled:opacity-40 disabled:cursor-not-allowed text-[#151312] text-[11px] font-bold px-3 py-2 rounded-lg transition-all cursor-pointer"
            >
              {isBusy && job?.kind === 'install' ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin" />
              ) : (
                <Download className="w-3.5 h-3.5" />
              )}
              Install engine
            </button>
            <p className="text-zinc-600 text-[10px] leading-relaxed">
              CorridorKey is licensed CC BY-NC-SA 4.0; non-commercial use only. Prism does not
              redistribute the engine or its weights.
            </p>
          </div>
        )}

        {runtimeReady && !selectedClip && (
          <EmptyState
            icon={<KeyRound className="w-5 h-5 text-zinc-500" />}
            title="No clip selected"
            body="Select a clip on the timeline to generate an alpha matte and despilled foreground."
          />
        )}

        {runtimeReady && selectedClip && (
          <div className="p-3.5 space-y-4">
            <div className="border-b border-white/10 pb-2.5">
              <div className="text-zinc-200 text-xs truncate font-medium">
                {selectedClip.sourcePath.split('/').pop()}
              </div>
              <div className="text-zinc-500 text-[10px] mt-0.5 font-mono">
                {selectedClip.inPoint.toFixed(2)}s – {selectedClip.outPoint.toFixed(2)}s source
              </div>
            </div>

            <label className="block">
              <span className="text-zinc-400 text-[10px] font-medium uppercase tracking-wider">Screen</span>
              <select
                value={screenColor}
                disabled={isBusy}
                onChange={(e) => setScreenColor(e.target.value as KeyerScreenColor)}
                className="mt-1.5 w-full bg-[#151312] border border-white/10 rounded-lg text-zinc-200 text-[11px] px-2.5 py-1.5 outline-none focus:border-[#e5a93c]/50 disabled:opacity-50"
              >
                <option value="auto">Auto-detect</option>
                <option value="green">Green screen</option>
                <option value="blue">Blue screen</option>
              </select>
            </label>

            <label className="block">
              <div className="flex items-center justify-between">
                <span className="text-zinc-400 text-[10px] font-medium uppercase tracking-wider">Despill</span>
                <span className="text-zinc-300 text-[10px] font-mono">{despill.toFixed(2)}</span>
              </div>
              <input
                type="range"
                min={0}
                max={1}
                step={0.05}
                value={despill}
                disabled={isBusy}
                onChange={(e) => setDespill(Number(e.target.value))}
                className="mt-2 w-full accent-[#e5a93c] disabled:opacity-50"
              />
            </label>

            <label className="flex items-center justify-between py-1">
              <span className="text-zinc-400 text-[10px] font-medium uppercase tracking-wider">
                Despeckle
              </span>
              <input
                type="checkbox"
                checked={despeckle}
                disabled={isBusy}
                onChange={(e) => setDespeckle(e.target.checked)}
                className="accent-[#e5a93c] w-3.5 h-3.5"
              />
            </label>

            {job && (job.status === 'queued' || job.status === 'processing') && (
              <div className="rounded-lg border border-white/10 bg-[#151312] p-3 space-y-2">
                <div className="flex items-center justify-between text-[10px]">
                  <span className="text-zinc-300">{job.stage || 'Working…'}</span>
                  <span className="text-zinc-500 font-mono">{Math.round(job.progress)}%</span>
                </div>
                <div className="h-1.5 rounded-full bg-white/10 overflow-hidden">
                  <div
                    className="h-full bg-[#e5a93c] transition-all duration-300"
                    style={{ width: `${Math.min(100, Math.max(2, job.progress))}%` }}
                  />
                </div>
                <button
                  onClick={() => void cancelJob()}
                  className="flex items-center gap-1 text-zinc-400 hover:text-red-400 text-[10px] font-medium cursor-pointer"
                >
                  <Square className="w-3 h-3" />
                  Cancel
                </button>
              </div>
            )}

            {job?.status === 'error' && (
              <Notice tone="error">{job.error || 'Keying failed.'}</Notice>
            )}
            {job?.status === 'cancelled' && (
              <Notice tone="muted">Job cancelled.</Notice>
            )}

            {keyer && (
              <div className="rounded-lg border border-[#34d399]/25 bg-[#34d399]/5 p-3 space-y-2">
                <div className="flex items-center justify-between">
                  <div className="flex items-center gap-2 text-[#34d399] text-[11px] font-semibold">
                    <Sparkles className="w-3.5 h-3.5" />
                    Matte ready
                  </div>
                  <button
                    onClick={toggleKeyer}
                    className="text-zinc-400 hover:text-white p-1 rounded-md hover:bg-white/5 cursor-pointer"
                    title={keyer.enabled ? 'Disable keyer' : 'Enable keyer'}
                  >
                    {keyer.enabled ? <Eye className="w-3.5 h-3.5" /> : <EyeOff className="w-3.5 h-3.5" />}
                  </button>
                </div>
                <div className="text-zinc-500 text-[10px] font-mono truncate">
                  {keyer.screenColor} · despill {keyer.despill.toFixed(2)}
                  {keyer.hasAudio ? ' · audio kept' : ' · no audio'}
                </div>
                <div className="text-zinc-600 text-[10px]">
                  {new Date(keyer.generatedAt).toLocaleString()}
                </div>
              </div>
            )}

            {keyer && (
              <BackdropControls
                background={keyer.background}
                onChange={setBackground}
                imagePaths={projectAssets.filter((a) => a.type === 'image').map((a) => a.path)}
              />
            )}

            <button
              onClick={() => void startKey()}
              disabled={isBusy}
              className="w-full flex items-center justify-center gap-2 bg-[#e5a93c] hover:bg-[#d4982f] disabled:opacity-40 disabled:cursor-not-allowed text-[#151312] text-[11px] font-bold px-3 py-2 rounded-lg transition-all cursor-pointer"
            >
              {isBusy && job?.kind === 'key' ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin" />
              ) : (
                <KeyRound className="w-3.5 h-3.5" />
              )}
              {keyer ? 'Regenerate key' : 'Generate key'}
            </button>

            {keyer && (
              <button
                onClick={removeKeyer}
                disabled={isBusy}
                className="w-full flex items-center justify-center gap-2 border border-white/10 hover:border-red-400/40 hover:text-red-400 disabled:opacity-40 text-zinc-400 text-[11px] font-medium px-3 py-2 rounded-lg transition-all cursor-pointer"
              >
                <Trash2 className="w-3.5 h-3.5" />
                Remove key
              </button>
            )}

            <p className="text-zinc-600 text-[10px] leading-relaxed">
              Preview and FFmpeg exports composite the generated matte live over
              the backdrop chosen above.
            </p>
          </div>
        )}
      </div>
    </PanelShell>
  );
};

/**
 * BackdropControls - Single-layer backdrop behind a keyed subject:
 * black, solid color, blurred plate, or a library photo.
 */
const BackdropControls: React.FC<{
  background?: KeyerBackground;
  onChange: (background: KeyerBackground | undefined) => void;
  imagePaths: string[];
}> = ({ background, onChange, imagePaths }) => {
  const type = background?.type ?? 'black';
  const selectClass =
    'mt-1.5 w-full bg-[#151312] border border-white/10 rounded-lg text-zinc-200 text-[11px] px-2.5 py-1.5 outline-none focus:border-[#e5a93c]/50';

  return (
    <div className="rounded-lg border border-white/10 bg-[#151312] p-3 space-y-2">
      <span className="text-zinc-400 text-[10px] font-medium uppercase tracking-wider block">
        Backdrop behind subject
      </span>
      <select
        value={type}
        onChange={(e) => {
          const next = e.target.value as KeyerBackground['type'];
          if (next === 'black') onChange(undefined);
          else if (next === 'color') onChange({ type: 'color', color: background?.color ?? '#1e3a5f' });
          else if (next === 'blur') onChange({ type: 'blur' });
          else onChange({ type: 'image', imagePath: background?.imagePath ?? imagePaths[0] ?? '' });
        }}
        className={selectClass}
      >
        <option value="black">Black</option>
        <option value="color">Solid color</option>
        <option value="blur">Blurred plate</option>
        <option value="image">Background photo</option>
      </select>

      {type === 'color' && (
        <label className="flex items-center justify-between">
          <span className="text-zinc-400 text-[10px] font-medium uppercase tracking-wider">Color</span>
          <input
            type="color"
            value={background?.color ?? '#1e3a5f'}
            onChange={(e) => onChange({ type: 'color', color: e.target.value })}
            className="w-10 h-6 rounded cursor-pointer bg-transparent border border-white/10"
          />
        </label>
      )}

      {type === 'image' && (
        <div className="space-y-1.5">
          {imagePaths.length > 0 && (
            <select
              value={background?.imagePath ?? ''}
              onChange={(e) => onChange({ type: 'image', imagePath: e.target.value })}
              className={selectClass}
            >
              <option value="">Choose a project photo…</option>
              {imagePaths.map((path) => (
                <option key={path} value={path}>
                  {path.split('/').pop()}
                </option>
              ))}
            </select>
          )}
          <input
            type="text"
            value={background?.imagePath ?? ''}
            onChange={(e) => onChange({ type: 'image', imagePath: e.target.value })}
            placeholder="Or paste an image path…"
            className="w-full bg-[#151312] border border-white/10 rounded-lg text-zinc-200 text-[11px] px-2.5 py-1.5 outline-none focus:border-[#e5a93c]/50 placeholder:text-zinc-600"
          />
        </div>
      )}
    </div>
  );
};

const PanelShell: React.FC<{ children: React.ReactNode }> = ({ children }) => (
  <div className="w-72 bg-[#1d1b1a] border-r border-white/10 flex flex-col shrink-0">
    {children}
  </div>
);

const EmptyState: React.FC<{ icon: React.ReactNode; title: string; body: string }> = ({
  icon,
  title,
  body,
}) => (
  <div className="flex-1 flex items-center justify-center p-6">
    <div className="text-center">
      <div className="flex justify-center mb-3">
        <div className="w-12 h-12 rounded-xl bg-[#151312] border border-white/10 flex items-center justify-center shadow-inner">
          {icon}
        </div>
      </div>
      <h3 className="text-zinc-200 text-xs font-medium mb-1">{title}</h3>
      <p className="text-zinc-500 text-[11px] leading-relaxed">{body}</p>
    </div>
  </div>
);

const Notice: React.FC<{ tone: 'error' | 'muted'; children: React.ReactNode }> = ({
  tone,
  children,
}) => (
  <div
    className={`m-3.5 rounded-lg border p-2.5 text-[10px] leading-relaxed flex items-start gap-2 ${
      tone === 'error'
        ? 'border-red-400/30 bg-red-400/5 text-red-300'
        : 'border-white/10 bg-white/5 text-zinc-400'
    }`}
  >
    {tone === 'error' && <AlertTriangle className="w-3.5 h-3.5 shrink-0 mt-0.5" />}
    <span>{children}</span>
  </div>
);

export default KeyPanel;
