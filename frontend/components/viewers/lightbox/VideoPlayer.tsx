import React, { useRef, useEffect, useCallback, useReducer, useState } from 'react';
import {
  Play, Pause, Volume2, VolumeX,
  Maximize, Minimize, PictureInPicture2,
  SkipBack, SkipForward, AlertCircle, RefreshCw, RotateCw, X, SlidersHorizontal,
  ChevronLeft, ChevronRight, RotateCcw,
} from 'lucide-react';
import { resolveUrl, API_BASE, withMediaToken } from '@/constants';
import { Dropdown } from '@/components/ui/Dropdown';
import { VideoPlayerProps } from './types';

/// Arrow-key scrub distance while a video is playing.
const ARROW_SEEK_SECONDS = 5;
import { formatDuration } from '@/utils/formatDuration';
import {
  useVideoPlayerStore,
  useVideoPlayerSettings,
  PLAYER_ACCENT_THEMES,
  PLAYER_UI_THEMES,
  PLAYER_ACTION_LABELS,
  PlayerAccentColor,
  PlayerPlaybackQuality,
  PlayerUiStyle,
  PlayerProgressIndicator,
  PlayerActionId,
} from '@/store/videoPlayerStore';

// ─── Constants ───────────────────────────────────────────────────────────────

const SPEED_OPTIONS = [0.25, 0.5, 0.75, 1, 1.25, 1.5, 2];
const CONTROLS_HIDE_DELAY_MS = 3000;
// Proxy encode polling cadence. The encode is async server-side (ffmpeg on
// the blocking pool); a 4K→720p transcode of a long clip can take minutes,
// so the overall budget is generous but finite.
const PROXY_POLL_INTERVAL_MS = 350;
const PROXY_POLL_TIMEOUT_MS = 15 * 60 * 1000;

const INCOMPATIBLE_CODECS = new Set([
  'hevc',
  'h265',
  'hev1',
  'hvc1',
  'prores',
  'dnxhd',
  'mpeg2video',
  'vc1',
]);

const HEVC_CODECS = new Set(['hevc', 'h265', 'hev1', 'hvc1']);

function isLikelyIncompatibleCodec(codec?: string | null, allowNativeHevc = false): boolean {
  if (!codec) return false;
  const c = codec.trim().toLowerCase();
  if (allowNativeHevc && HEVC_CODECS.has(c)) return false;
  return INCOMPATIBLE_CODECS.has(c);
}

interface ServerTranscodePolicy {
  policy: string;
  target_resolution: string;
  realtime_streaming: boolean;
  allow_native_hevc: boolean;
}

const DEFAULT_SERVER_POLICY: ServerTranscodePolicy = {
  policy: 'incompatible_only',
  target_resolution: 'auto',
  realtime_streaming: true,
  allow_native_hevc: false,
};

// ─── State Machine ────────────────────────────────────────────────────────────

type LoadState = 'loading' | 'ready' | 'error';

interface PlayerState {
  loadState: LoadState;
  isPlaying: boolean;
  currentTime: number;
  duration: number;
  isFullscreen: boolean;
  isPiP: boolean;
  showControls: boolean;
  showSpeedMenu: boolean;
}

type PlayerAction =
  | { type: 'LOAD_START' }
  | { type: 'METADATA_LOADED'; duration: number }   // fires early — enough to start playback
  | { type: 'CAN_PLAY'; duration: number }           // may fire late on large files
  | { type: 'ERROR' }
  | { type: 'PLAYING' }
  | { type: 'PAUSED' }
  | { type: 'TIME_UPDATE'; currentTime: number }
  | { type: 'DURATION_CHANGE'; duration: number }
  | { type: 'FULLSCREEN_CHANGE'; value: boolean }
  | { type: 'PIP_CHANGE'; value: boolean }
  | { type: 'SHOW_CONTROLS' }
  | { type: 'HIDE_CONTROLS' }
  | { type: 'TOGGLE_SPEED_MENU' }
  | { type: 'CLOSE_SPEED_MENU' }
  | { type: 'RETRY' };

const initialState: PlayerState = {
  loadState: 'loading',
  isPlaying: false,
  currentTime: 0,
  duration: 0,
  isFullscreen: false,
  isPiP: false,
  showControls: true,
  showSpeedMenu: false,
};

/**
 * Reducer for video player state machine.
 * Handles load lifecycle, playback, UI controls and error states.
 * @param state - Current player state.
 * @param action - Dispatched player action.
 * @returns Next player state.
 */
function playerReducer(state: PlayerState, action: PlayerAction): PlayerState {
  switch (action.type) {
    case 'LOAD_START':
      if (state.loadState === 'error') return state;
      return { ...state, loadState: 'loading', isPlaying: false, currentTime: 0, duration: 0 };
    case 'METADATA_LOADED': {
      const d = action.duration;
      const duration = (d && isFinite(d) && d > 0) ? d : state.duration;
      return { ...state, loadState: 'ready', duration };
    }
    case 'CAN_PLAY': {
      const d = action.duration;
      const duration = (d && isFinite(d) && d > 0) ? d : state.duration;
      return { ...state, loadState: 'ready', duration };
    }
    case 'ERROR':
      return { ...state, loadState: 'error', isPlaying: false };
    case 'RETRY':
      return { ...state, loadState: 'loading' };
    case 'PLAYING':
      return { ...state, isPlaying: true };
    case 'PAUSED':
      return { ...state, isPlaying: false };
    case 'TIME_UPDATE':
      return {
        ...state,
        loadState: state.loadState === 'loading' ? 'ready' : state.loadState,
        currentTime: action.currentTime,
      };
    case 'DURATION_CHANGE': {
      const d = action.duration;
      if (d && isFinite(d) && d > 0) {
        return {
          ...state,
          duration: d,
          loadState: state.loadState === 'loading' ? 'ready' : state.loadState,
        };
      }
      return state;
    }
    case 'FULLSCREEN_CHANGE':
      return { ...state, isFullscreen: action.value };
    case 'PIP_CHANGE':
      return { ...state, isPiP: action.value };
    case 'SHOW_CONTROLS':
      return { ...state, showControls: true };
    case 'HIDE_CONTROLS':
      return { ...state, showControls: false };
    case 'TOGGLE_SPEED_MENU':
      return { ...state, showSpeedMenu: !state.showSpeedMenu };
    case 'CLOSE_SPEED_MENU':
      return { ...state, showSpeedMenu: false };
    default:
      return state;
  }
}

// ─── Component ────────────────────────────────────────────────────────────────

/**
 * Full-featured video player with probe-driven codec gating: tries native
 * playback of the original first and transparently swaps to a server-generated
 * H.264/AAC proxy (served with HTTP Range support) when ffprobe says this
 * platform cannot decode the original. Custom controls, keyboard shortcuts,
 * PiP/fullscreen and auto-hide chrome.
 */
export const VideoPlayer: React.FC<VideoPlayerProps> = ({
  photo,
  onClose,
  autoPlay = true,
  onEnded: onEndedProp,
  hideControls = false,
  onPlayingChange,
}) => {
  const videoRef = useRef<HTMLVideoElement>(null);
  const containerRef = useRef<HTMLDivElement>(null);
  const hideTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const loadingTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const stallTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const seekDragRef = useRef(false);
  const progressBarRef = useRef<HTMLDivElement>(null);
  const [state, dispatch] = useReducer(playerReducer, initialState);
  const [dragPct, setDragPct] = useState<number | null>(null);
  const [manualRotation, setManualRotation] = useState(0);
  const [isConverting, setIsConverting] = useState(false);
  const [bufferedEnd, setBufferedEnd] = useState(0);
  const [isMiniPip, setIsMiniPip] = useState(false);
  const [showPlayerSettings, setShowPlayerSettings] = useState(false);
  const [serverPolicy, setServerPolicy] = useState<ServerTranscodePolicy>(DEFAULT_SERVER_POLICY);
  const serverPolicyRef = useRef<ServerTranscodePolicy>(serverPolicy);
  serverPolicyRef.current = serverPolicy;
  const [errorReason, setErrorReason] = useState<'codec' | 'transcode' | 'stall' | null>(null);

  useEffect(() => {
    let active = true;
    fetch(`${API_BASE}/api/v1/utilities/video-transcode-settings`)
      .then((res) => (res.ok ? res.json() : null))
      .then((data) => {
        if (active && data?.settings) {
          setServerPolicy((prev) => ({ ...prev, ...data.settings }));
        }
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, []);
  const [reloadNonce, setReloadNonce] = useState(0);
  const retriedWithTranscodeRef = useRef(false);
  const proxyWarmRequestedRef = useRef(false);
  const extendedTimeoutRef = useRef(false);
  const pollIntervalRef = useRef<ReturnType<typeof setInterval> | null>(null);
  const loadSeqRef = useRef(0);
  const attemptRef = useRef(0);
  const lastProxyPathRef = useRef<string | null>(null);
  const probedPathRef = useRef<string | null>(null);
  const isConvertingRef = useRef(isConverting);
  isConvertingRef.current = isConverting;
  const { volume, isMuted, playbackRate, setVolume, setMuted, setPlaybackRate } =
    useVideoPlayerStore();
  const playerSettings = useVideoPlayerSettings();
  const accentTheme = PLAYER_ACCENT_THEMES[playerSettings.accentColor];
  const uiTheme = PLAYER_UI_THEMES[playerSettings.uiStyle];
  const effectiveAutoPlay = hideControls ? autoPlay : playerSettings.autoPlay;
  const effectiveLoop = !hideControls && playerSettings.loop;
  const seekStep = playerSettings.seekStepSeconds;

  const onEndedPropRef = useRef(onEndedProp);
  onEndedPropRef.current = onEndedProp;
  const onPlayingChangeRef = useRef(onPlayingChange);
  onPlayingChangeRef.current = onPlayingChange;
  useEffect(() => {
    onPlayingChangeRef.current?.(state.isPlaying);
  }, [state.isPlaying]);
  const autoPlayRef = useRef(effectiveAutoPlay);
  autoPlayRef.current = effectiveAutoPlay;
  const photoDurationRef = useRef(photo.duration ?? 0);
  photoDurationRef.current = photo.duration ?? 0;

  const targetProxyHeight = (() => {
    if (playerSettings.playbackQuality === '720p') return 720;
    if (playerSettings.playbackQuality === '1080p') return 1080;
    switch (serverPolicy.target_resolution) {
      case '480p':
        return 480;
      case '720p':
        return 720;
      case '1080p':
        return 1080;
      case '1440p':
        return 1440;
      case '2160p':
      case '4k':
        return 2160;
      case 'original':
        return Math.max(480, photo.height || 1080);
      default:
        return photo.height >= 1080 ? 1080 : 720;
    }
  })();

  // Probe-driven source model: start optimistic with the original file when
  // likely decodable, or immediately stream live fragmented MP4 + build a
  // persistent proxy when codec metadata /probe / media-error says otherwise.
  const nativeSrc = resolveUrl(`local://${photo.path}`);
  const liveTranscodeUrlFor = useCallback(
    (sourcePath: string, height: number) =>
      withMediaToken(
        `${API_BASE}/api/v1/nle/stream-transcode?path=${encodeURIComponent(sourcePath)}&height=${height}`,
      ),
    [],
  );
  const [activeSrc, setActiveSrc] = useState<string>(() =>
    isLikelyIncompatibleCodec(photo.codec) ? '' : nativeSrc,
  );

  /** Bumps the attempt counter and appends it as a cache-busting query param. */
  const withAttempt = useCallback((url: string) => {
    attemptRef.current += 1;
    return `${url}${url.includes('?') ? '&' : '?'}r=${attemptRef.current}`;
  }, []);

  /** Stops any in-flight proxy encode polling. */
  const stopProxyPolling = useCallback(() => {
    if (pollIntervalRef.current) {
      clearInterval(pollIntervalRef.current);
      pollIntervalRef.current = null;
    }
  }, []);

  /** Stream URL for a finished proxy (Range-capable gated file server). */
  const streamUrlFor = useCallback(
    (proxyPath: string) => withMediaToken(`${API_BASE}/api/v1/nle/stream?path=${encodeURIComponent(proxyPath)}`),
    [],
  );

  /**
   * Starts instant live fMP4 transcode streaming so the first frame plays in
   * < 0.5s without running a second competing ffmpeg process at click time.
   * `/api/v1/nle/stream-transcode` automatically serves the cached `+faststart`
   * proxy with Range support if it already exists on disk.
   */
  const startProxyFlow = useCallback(
    (seq: number) => {
      if (seq !== loadSeqRef.current) return;
      if (serverPolicy.policy === 'disabled') {
        setIsConverting(false);
        setErrorReason('codec');
        dispatch({ type: 'ERROR' });
        return;
      }
      stopProxyPolling();
      retriedWithTranscodeRef.current = true;
      extendedTimeoutRef.current = true;
      setIsConverting(true);
      setErrorReason(null);
      dispatch({ type: 'RETRY' });

      if (serverPolicy.realtime_streaming) {
        setActiveSrc(withAttempt(liveTranscodeUrlFor(photo.path, targetProxyHeight)));
        return;
      }

      // Real-time streaming disabled: request offline proxy encode and poll until ready
      setActiveSrc('');
      const fail = (detail: string) => {
        if (seq !== loadSeqRef.current) return;
        console.error(`[VideoPlayer] Proxy flow failed — ${detail}`);
        stopProxyPolling();
        setIsConverting(false);
        setErrorReason('transcode');
        dispatch({ type: 'ERROR' });
      };
      const applyProxy = (proxyPath: string) => {
        if (seq !== loadSeqRef.current) return;
        lastProxyPathRef.current = proxyPath;
        stopProxyPolling();
        setIsConverting(false);
        setErrorReason(null);
        dispatch({ type: 'RETRY' });
        setActiveSrc(withAttempt(streamUrlFor(proxyPath)));
      };
      const poll = (jobId: string) => {
        const startedAt = Date.now();
        pollIntervalRef.current = setInterval(async () => {
          try {
            const res = await fetch(`${API_BASE}/api/v1/nle/clips/proxy/${jobId}`);
            const j = await res.json();
            if (j.status === 'ready' && j.proxy_path) applyProxy(j.proxy_path);
            else if (j.status === 'error' || j.status === 'not_found') fail(`proxy job ${j.status}`);
            else if (Date.now() - startedAt > PROXY_POLL_TIMEOUT_MS) fail('proxy encode timed out');
          } catch (e) {
            fail(`proxy poll error: ${e}`);
          }
        }, PROXY_POLL_INTERVAL_MS);
      };
      fetch(`${API_BASE}/api/v1/nle/clips/proxy`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ source_path: photo.path, target_height: targetProxyHeight }),
      })
        .then(async (res) => {
          const j = await res.json().catch(() => ({}));
          if (!res.ok) return fail(j?.message ?? `HTTP ${res.status}`);
          if (j.status === 'ready' && j.proxy_path) return applyProxy(j.proxy_path);
          if (j.status === 'processing' && j.job_id) return poll(j.job_id);
          return fail(`unexpected proxy status: ${j.status}`);
        })
        .catch((e) => fail(`proxy request error: ${e}`));
    },
    [
      photo.path,
      targetProxyHeight,
      serverPolicy.policy,
      serverPolicy.realtime_streaming,
      stopProxyPolling,
      streamUrlFor,
      liveTranscodeUrlFor,
      withAttempt,
    ],
  );
  const effectivePct =
    dragPct !== null
      ? dragPct
      : state.duration > 0
      ? Math.min(100, (state.currentTime / state.duration) * 100)
      : 0;
  const bufferedPct =
    state.duration > 0
      ? Math.min(100, Math.max(effectivePct, (bufferedEnd / state.duration) * 100))
      : 0;
  // HTML5 <video> elements in modern browsers natively auto-rotate videos according
  // to MP4 display matrix metadata. Transcoded/HLS videos have rotation baked into
  // frames by FFmpeg. Applying photo.rotation via CSS transform causes double rotation
  // (video displayed sideways/upside down). CSS transform is strictly for manual user rotation.
  const effectiveRotation = ((manualRotation % 360) + 360) % 360;
  const isQuarterTurn = effectiveRotation === 90 || effectiveRotation === 270;
  const videoTransform = manualRotation !== 0 ? `rotate(${manualRotation}deg)` : undefined;
  const videoStyle = {
    transform: videoTransform,
    maxWidth: isQuarterTurn ? '100vh' : '100%',
    maxHeight: isQuarterTurn ? '100vw' : '100%',
  } as const;

  // ── Controls auto-hide ────────────────────────────────────────────────────

  /** Schedules auto-hiding of player controls after the hide delay. */
  const scheduleHide = useCallback(() => {
    if (hideTimerRef.current) clearTimeout(hideTimerRef.current);
    hideTimerRef.current = setTimeout(() => dispatch({ type: 'HIDE_CONTROLS' }), CONTROLS_HIDE_DELAY_MS);
  }, []);

  /**
   * Handles unrecoverable playback failure: kicks off the H.264 proxy flow
   * once (covering probe failures and container-level demux errors), then
   * surfaces an honest error state.
   */
  const handlePlaybackFailure = useCallback(() => {
    if (loadingTimeoutRef.current) clearTimeout(loadingTimeoutRef.current);
    if (stallTimeoutRef.current) clearTimeout(stallTimeoutRef.current);
    if (isConvertingRef.current) return; // proxy already in flight — let it finish
    if (!retriedWithTranscodeRef.current) {
      extendedTimeoutRef.current = true;
      console.warn(`[VideoPlayer] Playback failed — requesting H.264 proxy (path=${photo.path})`);
      startProxyFlow(loadSeqRef.current);
      return;
    }
    console.error('[VideoPlayer] Giving up — proxy flow already attempted for this photo');
    setErrorReason('codec');
    setIsConverting(false);
    dispatch({ type: 'ERROR' });
  }, [photo.path, startProxyFlow]);

  const handlePlaybackFailureRef = useRef(handlePlaybackFailure);
  handlePlaybackFailureRef.current = handlePlaybackFailure;
  const isPlayingRef = useRef(state.isPlaying);
  isPlayingRef.current = state.isPlaying;

  /** Immediately shows controls and re-schedules hide when playing. */
  const showControlsNow = useCallback(() => {
    dispatch({ type: 'SHOW_CONTROLS' });
    if (isPlayingRef.current) scheduleHide();
  }, [scheduleHide]);

  useEffect(() => {
    if (state.isPlaying) {
      scheduleHide();
    } else {
      if (hideTimerRef.current) clearTimeout(hideTimerRef.current);
      dispatch({ type: 'SHOW_CONTROLS' });
    }
    return () => { if (hideTimerRef.current) clearTimeout(hideTimerRef.current); };
  }, [state.isPlaying, scheduleHide]);
  useEffect(() => {
    if (state.loadState === 'loading') {
      // A slow-but-playable source (e.g. original on an external drive) can
      // take several seconds to reach loadedmetadata; a short timer here
      // swapped playable originals into a minutes-long transcode. Real codec
      // failures surface via the media 'error' event long before this fires.
      const ms = extendedTimeoutRef.current ? 90_000 : 10_000;
      loadingTimeoutRef.current = setTimeout(() => {
        console.warn(`[VideoPlayer] Initial load timeout (${ms}ms) — falling back to transcode`);
        handlePlaybackFailureRef.current?.();
      }, ms);
    }
    if (stallTimeoutRef.current) clearTimeout(stallTimeoutRef.current);
    return () => {
      if (loadingTimeoutRef.current) clearTimeout(loadingTimeoutRef.current);
    };
  }, [state.loadState]);

  // ── Probe-driven load orchestration ───────────────────────────────────────
  // Optimistically point the element at the original, ask the backend what it
  // actually contains, and start preparing an H.264 proxy up-front when the
  // probe says this platform cannot decode it. If the probe fails or lies,
  // the media-error path runs the same proxy flow as a safety net.

  useEffect(() => {
    const seq = ++loadSeqRef.current;
    stopProxyPolling();
    retriedWithTranscodeRef.current = false;
    proxyWarmRequestedRef.current = false;
    extendedTimeoutRef.current = false;
    setIsConverting(false);
    setBufferedEnd(0);
    setErrorReason(null);

    // Photo changed: forget the previous photo's proxy so a stale cutout of
    // some other file is never played. A manual retry (same path) reuses a
    // proxy that already succeeded instead of re-fetching the known-bad
    // original.
    if (probedPathRef.current !== photo.path) {
      probedPathRef.current = photo.path;
      lastProxyPathRef.current = null;
      setManualRotation(0);
    }

    if (lastProxyPathRef.current) {
      setActiveSrc(withAttempt(streamUrlFor(lastProxyPathRef.current)));
      return () => stopProxyPolling();
    }

    if (
      serverPolicy.policy !== 'disabled' &&
      (serverPolicy.policy === 'all' ||
        isLikelyIncompatibleCodec(photo.codec, serverPolicy.allow_native_hevc))
    ) {
      startProxyFlow(seq);
      return () => stopProxyPolling();
    }

    // Mount already initialized src to nativeSrc; re-setting the same target
    // would abort and restart the element's metadata fetch on every open.
    // Only bump the attempt counter when the target actually differs
    // (photo switch or manual retry).
    const attemptUrl = withAttempt(nativeSrc);
    setActiveSrc((prev) => (prev === nativeSrc ? prev : attemptUrl));

    fetch(`${API_BASE}/api/v1/nle/clips/probe`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ source_path: photo.path }),
    })
      .then(async (res) => {
        if (!res.ok) throw new Error(`probe HTTP ${res.status}`);
        return res.json();
      })
      .then((info) => {
        if (seq !== loadSeqRef.current) return;
        console.log(
          `[VideoPlayer] probe — codec=${info.codec} pix_fmt=${info.pix_fmt} ` +
          `audio=${info.audio_codec} browser_compatible=${info.browser_compatible}`
        );
        if (!info.browser_compatible && serverPolicyRef.current.policy !== 'disabled') {
          if (serverPolicyRef.current.allow_native_hevc && HEVC_CODECS.has((info.codec || '').toLowerCase())) {
            return;
          }
          console.warn('[VideoPlayer] Original not decodable here — preparing proxy up-front');
          startProxyFlow(seq);
        }
      })
      .catch((e) => {
        // No ffprobe or probe failure: rely on native playback plus the
        // error-driven proxy fallback.
        console.warn(`[VideoPlayer] probe failed (${e}); relying on native playback`);
      });

    return () => stopProxyPolling();
  }, [photo.path, photo.codec, reloadNonce, nativeSrc, startProxyFlow, stopProxyPolling, streamUrlFor, withAttempt]);

  useEffect(() => {
    const v = videoRef.current;
    if (!v) return;

    fetch(`${API_BASE}/api/v1/utilities/background-jobs/pause`, { method: 'POST' })
      .catch(() => console.warn('[VideoPlayer] Failed to pause background jobs'));

    v.volume = volume;
    v.muted = isMuted;
    v.playbackRate = playbackRate;

    // ── Native <video> path (original, or proxy once /probe swapped it in) ──

    const onLoadStart = () => {
      console.log(
        `[VideoPlayer] loadstart — src=${v.src.slice(0, 120)} ` +
        `container=${photo.path?.split('.').pop() ?? '?'}`
      );
      dispatch({ type: 'LOAD_START' });
    };
    const onLoadedMetadata = () => {
      if (loadingTimeoutRef.current) clearTimeout(loadingTimeoutRef.current);
      if (stallTimeoutRef.current) clearTimeout(stallTimeoutRef.current);

      console.log(
        `[VideoPlayer] loadedmetadata — duration=${v.duration} ` +
        `(${isFinite(v.duration) ? v.duration.toFixed(2) + 's' : 'Infinity/NaN'}) ` +
        `readyState=${v.readyState} videoWidth=${v.videoWidth}x${v.videoHeight}`
      );

      if (v.duration === 0) {
        console.warn('[VideoPlayer] duration=0 after loadedmetadata — container likely undecipherable, falling back to transcode');
        handlePlaybackFailureRef.current?.();
        return;
      }

      if (!isFinite(v.duration)) {
        console.warn(
          `[VideoPlayer] duration=${v.duration} (not finite) after loadedmetadata — ` +
          `backend may still be transcoding or serving an fMP4 stream. ` +
          `Proceeding anyway; will retry duration on durationchange.`
        );
      }

      setIsConverting(false);
      const vDur = isFinite(v.duration) && v.duration > 0 ? v.duration : 0;
      const effectiveDuration = Math.max(vDur, photoDurationRef.current);
      dispatch({ type: 'METADATA_LOADED', duration: effectiveDuration });
      if (autoPlayRef.current) {
        v.play().catch((err) => {
          console.warn(`[VideoPlayer] autoplay rejected: ${err.message}`);
        });
      }
    };

    const updateBuffered = () => {
      if (v.buffered && v.buffered.length > 0) {
        setBufferedEnd(v.buffered.end(v.buffered.length - 1));
      }
    };

    const onCanPlay = () => {
      if (loadingTimeoutRef.current) clearTimeout(loadingTimeoutRef.current);
      if (stallTimeoutRef.current) clearTimeout(stallTimeoutRef.current);
      console.log(
        `[VideoPlayer] canplay — duration=${v.duration} readyState=${v.readyState}`
      );
      updateBuffered();
      const vDur = isFinite(v.duration) && v.duration > 0 ? v.duration : 0;
      const effectiveDuration = Math.max(vDur, photoDurationRef.current);
      dispatch({ type: 'CAN_PLAY', duration: effectiveDuration });
    };
    const onDurationChange = () => {
      console.log(
        `[VideoPlayer] durationchange — duration=${v.duration} ` +
        `(${isFinite(v.duration) ? v.duration.toFixed(2) + 's' : 'non-finite'})`
      );
      updateBuffered();
      const vDur = isFinite(v.duration) && v.duration > 0 ? v.duration : 0;
      const effectiveDuration = Math.max(vDur, photoDurationRef.current);
      if (effectiveDuration > 0) {
        dispatch({ type: 'DURATION_CHANGE', duration: effectiveDuration });
      }
    };
    const onTimeUpdate = () => {
      updateBuffered();
      if (!seekDragRef.current) dispatch({ type: 'TIME_UPDATE', currentTime: v.currentTime });
    };

    const onPlay  = () => {
      console.log(`[VideoPlayer] playing — currentTime=${v.currentTime.toFixed(2)}s`);
      dispatch({ type: 'PLAYING' });
      // Once playback is visibly running, ensure the seekable proxy is cached
      // on disk for future opens without competing with initial startup.
      if (retriedWithTranscodeRef.current && !proxyWarmRequestedRef.current) {
        proxyWarmRequestedRef.current = true;
        fetch(`${API_BASE}/api/v1/nle/clips/proxy`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({
            source_path: photo.path,
            target_height: targetProxyHeight,
          }),
        }).catch(() => {});
      }
    };
    const onPause = () => {
      console.log(`[VideoPlayer] paused — currentTime=${v.currentTime.toFixed(2)}s`);
      dispatch({ type: 'PAUSED' });
    };
    const onError = () => {
      const err = v.error;
      console.error(
        `[VideoPlayer] media error — code=${err?.code} message=${err?.message} ` +
        `src=${v.src.slice(0, 120)} networkState=${v.networkState} readyState=${v.readyState}`
      );
      handlePlaybackFailureRef.current?.();
    };

    const onStalled = () => {
      console.warn(
        `[VideoPlayer] stalled — currentTime=${v.currentTime.toFixed(2)}s ` +
        `networkState=${v.networkState} readyState=${v.readyState} ` +
        `buffered=${v.buffered.length > 0 ? v.buffered.end(v.buffered.length - 1).toFixed(2) + 's' : 'none'}`
      );
      if (stallTimeoutRef.current) clearTimeout(stallTimeoutRef.current);
      stallTimeoutRef.current = setTimeout(() => {
        console.error('[VideoPlayer] stall timeout (10s) — triggering playback failure');
        setErrorReason('stall');
        handlePlaybackFailureRef.current?.();
      }, 10_000);
    };
    const onAbort = () => {
      console.warn(
        `[VideoPlayer] abort — networkState=${v.networkState} readyState=${v.readyState}`
      );
      if (!isConvertingRef.current && !retriedWithTranscodeRef.current) {
        console.warn('[VideoPlayer] Native playback aborted by browser — triggering immediate transcode fallback');
        handlePlaybackFailureRef.current?.();
      }
    };

    const onEnded = () => {
      console.log(`[VideoPlayer] ended`);
      onEndedPropRef.current?.();
    };
    const onFsChange = () =>
      dispatch({ type: 'FULLSCREEN_CHANGE', value: !!document.fullscreenElement });

    const onPiPEnter = () => dispatch({ type: 'PIP_CHANGE', value: true });
    const onPiPLeave = () => dispatch({ type: 'PIP_CHANGE', value: false });

    v.addEventListener('loadstart', onLoadStart);
    v.addEventListener('loadedmetadata', onLoadedMetadata);
    v.addEventListener('canplay', onCanPlay);
    v.addEventListener('durationchange', onDurationChange);
    v.addEventListener('progress', updateBuffered);
    v.addEventListener('timeupdate', onTimeUpdate);
    v.addEventListener('play', onPlay);
    v.addEventListener('pause', onPause);
    v.addEventListener('error', onError);
    v.addEventListener('stalled', onStalled);
    v.addEventListener('abort', onAbort);
    v.addEventListener('ended', onEnded);
    v.addEventListener('enterpictureinpicture', onPiPEnter);
    v.addEventListener('leavepictureinpicture', onPiPLeave);
    document.addEventListener('fullscreenchange', onFsChange);

    return () => {
      // Resume background jobs on player unmount
      fetch(`${API_BASE}/api/v1/utilities/background-jobs/resume`, { method: 'POST' }).catch(() => {});

      if (pollIntervalRef.current) {
        clearInterval(pollIntervalRef.current);
        pollIntervalRef.current = null;
      }

      v.removeEventListener('loadstart', onLoadStart);
      v.removeEventListener('loadedmetadata', onLoadedMetadata);
      v.removeEventListener('canplay', onCanPlay);
      v.removeEventListener('durationchange', onDurationChange);
      v.removeEventListener('progress', updateBuffered);
      v.removeEventListener('timeupdate', onTimeUpdate);
      v.removeEventListener('play', onPlay);
      v.removeEventListener('pause', onPause);
      v.removeEventListener('error', onError);
      v.removeEventListener('stalled', onStalled);
      v.removeEventListener('abort', onAbort);
      v.removeEventListener('ended', onEnded);
      v.removeEventListener('enterpictureinpicture', onPiPEnter);
      v.removeEventListener('leavepictureinpicture', onPiPLeave);
      document.removeEventListener('fullscreenchange', onFsChange);

      // Clean up timeouts
      if (stallTimeoutRef.current) clearTimeout(stallTimeoutRef.current as unknown as number);

      // Clean up on unmount so WebKitGTK releases the decode pipeline
      v.pause();
      v.removeAttribute('src');
      v.load();
    };
  }, []);

  useEffect(() => {
    const v = videoRef.current;
    if (v && v.readyState >= 1) {
      if (loadingTimeoutRef.current) clearTimeout(loadingTimeoutRef.current as unknown as number);
      dispatch({ type: 'METADATA_LOADED', duration: v.duration });
      if (autoPlayRef.current) {
        v.play().catch(() => {});
      }
    }
  }, []);

  // ── Playback actions ──────────────────────────────────────────────────────

  /** Toggles play/pause when the video is ready. */
  const togglePlay = useCallback(() => {
    const v = videoRef.current;
    if (!v || state.loadState !== 'ready') return;
    if (v.paused) {
      v.play().catch(() => {});
    } else {
      v.pause();
    }
  }, [state.loadState]);

  /**
   * Seeks relative to currentTime, clamping to [0, duration].
   * @param deltaSec - Seconds to seek (negative for backwards).
   */
  const seek = useCallback((deltaSec: number) => {
    const v = videoRef.current;
    if (!v) return;
    v.currentTime = Math.max(0, Math.min(v.duration || 0, v.currentTime + deltaSec));
  }, []);

  /**
   * Sets volume/mute in both the video element and the global store.
   * @param val - Volume in 0-1 range.
   */
  const handleVolumeChange = useCallback((val: number) => {
    const v = videoRef.current;
    if (!v) return;
    const clamped = Math.max(0, Math.min(1, val));
    v.volume = clamped;
    v.muted = clamped === 0;
    setVolume(clamped);
    setMuted(clamped === 0);
  }, [setVolume, setMuted]);

  /** Toggles muted state on the video element. */
  const toggleMute = useCallback(() => {
    const v = videoRef.current;
    if (!v) return;
    const next = !v.muted;
    v.muted = next;
    setMuted(next);
  }, [setMuted]);

  /**
   * Sets playback rate and closes the speed menu.
   * @param rate - New playback rate multiplier.
   */
  const handleSpeedChange = useCallback((rate: number) => {
    const v = videoRef.current;
    if (v) v.playbackRate = rate;
    setPlaybackRate(rate);
    dispatch({ type: 'CLOSE_SPEED_MENU' });
  }, [setPlaybackRate]);

  /** Toggles fullscreen on the player container. */
  const toggleFullscreen = useCallback(() => {
    const c = containerRef.current;
    if (!c) return;
    if (document.fullscreenElement) {
      void document.exitFullscreen();
    } else {
      void c.requestFullscreen();
    }
  }, []);

  /** Toggles Picture-in-Picture (native PiP with floating mini-player fallback). */
  const togglePiP = useCallback(async () => {
    const v = videoRef.current;
    if (!v) return;
    if (isMiniPip) {
      setIsMiniPip(false);
      return;
    }
    if (document.pictureInPictureElement) {
      try {
        await document.exitPictureInPicture();
      } catch {
        // ignore
      }
      return;
    }
    if (
      document.pictureInPictureEnabled &&
      typeof v.requestPictureInPicture === 'function' &&
      v.readyState >= 1
    ) {
      try {
        await v.requestPictureInPicture();
        return;
      } catch (err) {
        console.warn(`[VideoPlayer] Native PiP unavailable, using mini-player: ${err}`);
      }
    }
    setIsMiniPip(true);
  }, [isMiniPip]);

  /** Rotates the video 90° clockwise (CSS only, cumulative so 270° -> 360° animates right). */
  const rotateClockwise = useCallback(() => {
    setManualRotation((prev) => prev + 90);
    showControlsNow();
  }, [showControlsNow]);

  /** Manually re-runs the probe-driven load (native first, proxy on demand). */
  const retry = useCallback(() => {
    dispatch({ type: 'RETRY' });
    setReloadNonce((n) => n + 1);
    console.log(`[VideoPlayer] Manual retry — re-running probe-driven load for ${photo.path}`);
  }, [photo.path]);

  // ── Progress bar drag ─────────────────────────────────────────────────────

  /**
   * Calculates pointer X position as 0-1 fraction within an element.
   * @param e - Mouse event.
   * @param el - Target element for bounds.
   * @returns Clamped fraction 0-1.
   */
  const calcPct = (e: React.MouseEvent | MouseEvent, el: HTMLElement) => {
    const rect = el.getBoundingClientRect();
    return Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
  };

  /** Begins scrubbing on the progress bar via mouse drag. */
  const handleProgressMouseDown = useCallback((e: React.MouseEvent<HTMLDivElement>) => {
    e.preventDefault();
    seekDragRef.current = true;
    const pct = calcPct(e, e.currentTarget);
    setDragPct(pct * 100);

    const onMove = (ev: MouseEvent) => {
      const bar = progressBarRef.current;
      if (!bar) return;
      const p = calcPct(ev, bar);
      setDragPct(p * 100);
    };

    const onUp = (ev: MouseEvent) => {
      seekDragRef.current = false;
      const bar = progressBarRef.current;
      const v = videoRef.current;
      if (bar && v) {
        const totalDur =
          state.duration > 0
            ? state.duration
            : isFinite(v.duration)
            ? v.duration
            : 0;
        if (totalDur > 0) {
          const p = calcPct(ev, bar);
          const targetTime = p * totalDur;
          const maxSeekable =
            isFinite(v.duration) && v.duration > 0
              ? v.duration
              : v.buffered && v.buffered.length > 0
              ? v.buffered.end(v.buffered.length - 1)
              : targetTime;
          v.currentTime = Math.min(targetTime, maxSeekable);
        }
      }
      setDragPct(null);
      window.removeEventListener('mousemove', onMove);
      window.removeEventListener('mouseup', onUp);
    };

    window.addEventListener('mousemove', onMove);
    window.addEventListener('mouseup', onUp);
  }, [state.duration]);

  // ── Keyboard shortcuts ────────────────────────────────────────────────────
  // When hideControls (slideshow), defer navigation/escape to Lightbox.

  useEffect(() => {
    if (hideControls) return;

    const handleKey = (e: KeyboardEvent) => {
      const tag = (e.target as HTMLElement).tagName;
      if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return;

      switch (e.key) {
        case ' ':
        case 'Spacebar':
          e.preventDefault();
          togglePlay();
          showControlsNow();
          break;
        case 'ArrowLeft':
          if (e.shiftKey) {
            e.preventDefault();
            seek(-seekStep);
            showControlsNow();
          } else if (state.isPlaying) {
            // While playing, arrows scrub; when paused they change media,
            // which the Lightbox handles.
            e.preventDefault();
            seek(-ARROW_SEEK_SECONDS);
            showControlsNow();
          }
          break;
        case 'ArrowRight':
          if (e.shiftKey) {
            e.preventDefault();
            seek(seekStep);
            showControlsNow();
          } else if (state.isPlaying) {
            e.preventDefault();
            seek(ARROW_SEEK_SECONDS);
            showControlsNow();
          }
          break;
        case 'ArrowUp':
          e.preventDefault();
          handleVolumeChange((videoRef.current?.volume ?? 1) + 0.1);
          break;
        case 'ArrowDown':
          e.preventDefault();
          handleVolumeChange((videoRef.current?.volume ?? 1) - 0.1);
          break;
        case 'f':
        case 'F':
          e.preventDefault();
          toggleFullscreen();
          break;
        case 'm':
        case 'M':
          e.preventDefault();
          toggleMute();
          break;
        case 'r':
        case 'R':
          e.preventDefault();
          rotateClockwise();
          break;
        case 'p':
        case 'P':
          e.preventDefault();
          togglePiP();
          break;
        case 'Escape':
          if (document.fullscreenElement) {
            document.exitFullscreen();
          } else if (isMiniPip) {
            setIsMiniPip(false);
          } else {
            onClose?.();
          }
          break;
      }
    };

    window.addEventListener('keydown', handleKey);
    return () => window.removeEventListener('keydown', handleKey);
  }, [hideControls, togglePlay, seek, seekStep, toggleMute, toggleFullscreen, togglePiP, isMiniPip, handleVolumeChange, rotateClockwise, onClose,
      showControlsNow, state.isPlaying]);

  // ── Render ────────────────────────────────────────────────────────────────

  const effectiveVolume = isMuted ? 0 : volume;

  return (
    <div
      ref={containerRef}
      className={
        isMiniPip
          ? 'fixed bottom-6 right-6 w-80 aspect-video rounded-2xl overflow-hidden bg-black border border-white/15 shadow-2xl z-[90] select-none group/pip'
          : 'absolute inset-0 flex items-center justify-center bg-black select-none'
      }
      onMouseMove={showControlsNow}
      onMouseLeave={() => state.isPlaying && dispatch({ type: 'HIDE_CONTROLS' })}
    >
      <video
        ref={videoRef}
        src={activeSrc || undefined}
        className="w-full h-full object-contain transition-transform duration-200"
        style={videoStyle}
        autoPlay={effectiveAutoPlay}
        loop={effectiveLoop}
        playsInline
        preload="auto"
        crossOrigin="anonymous"
        onClick={togglePlay}
        onDoubleClick={isMiniPip ? () => setIsMiniPip(false) : toggleFullscreen}
      />

      {isMiniPip && (
        <div
          className="absolute inset-x-0 bottom-0 p-2 bg-gradient-to-t from-black/85 via-black/40 to-transparent flex items-center justify-between gap-2 opacity-0 group-hover/pip:opacity-100 transition-opacity z-30"
          onClick={(e) => e.stopPropagation()}
        >
          <div className="flex items-center gap-1">
            <button
              className="w-7 h-7 rounded-full bg-white/15 hover:bg-white/25 text-white flex items-center justify-center transition-colors"
              onClick={togglePlay}
              title={state.isPlaying ? 'Pause' : 'Play'}
            >
              {state.isPlaying ? <Pause size={13} /> : <Play size={13} className="ml-0.5" />}
            </button>
            <button
              className="w-7 h-7 rounded-full hover:bg-white/15 text-white/80 hover:text-white flex items-center justify-center transition-colors"
              onClick={toggleMute}
              title={isMuted ? 'Unmute' : 'Mute'}
            >
              {isMuted || effectiveVolume === 0 ? <VolumeX size={13} /> : <Volume2 size={13} />}
            </button>
            <span className="text-[10px] font-mono text-white/75 tabular-nums ml-1">
              {formatDuration(state.currentTime)} / {formatDuration(state.duration)}
            </span>
          </div>
          <div className="flex items-center gap-1">
            <button
              className="w-7 h-7 rounded-full hover:bg-white/15 text-white/80 hover:text-white flex items-center justify-center transition-colors"
              onClick={() => setIsMiniPip(false)}
              title="Back to full view"
            >
              <Maximize size={13} />
            </button>
            {onClose && (
              <button
                className="w-7 h-7 rounded-full hover:bg-white/15 text-white/80 hover:text-white flex items-center justify-center transition-colors"
                onClick={() => {
                  setIsMiniPip(false);
                  onClose();
                }}
                title="Close"
              >
                <X size={13} />
              </button>
            )}
          </div>
        </div>
      )}

      {state.isPiP && !isMiniPip && (
        <div className="absolute inset-0 flex flex-col items-center justify-center gap-3 bg-black/80 z-20">
          <PictureInPicture2 size={32} className="text-purple-400" />
          <p className="text-sm text-white/80">Playing in Picture-in-Picture</p>
          <button
            className="px-4 py-1.5 rounded-full bg-white/10 hover:bg-white/20 border border-white/15 text-xs text-white transition-colors"
            onClick={togglePiP}
          >
            Return to Player
          </button>
        </div>
      )}

      {state.loadState === 'error' && (
        <div className="absolute inset-0 flex flex-col items-center justify-center gap-4 pointer-events-none">
          <div className="flex flex-col items-center gap-2 text-center">
            <AlertCircle size={36} className="text-red-400/70" />
            <p className="text-white/60 text-sm">Failed to play video</p>
            <p className="text-white/30 text-xs max-w-xs leading-relaxed">
              {errorReason === 'transcode'
                ? 'Video conversion failed. The file may be corrupted or use an unsupported encoding.'
                : errorReason === 'stall'
                ? 'Video playback stalled. The file may be too large or use an unsupported profile.'
                : 'This video could not be played. The format or codec may not be supported on this platform.'}
            </p>
            <p className="text-white/20 text-[10px] max-w-xs break-all">{photo.path}</p>
          </div>
          <button
            className="pointer-events-auto flex items-center gap-2 px-4 py-2 rounded-xl bg-white/10 border border-white/15 text-white/70 text-sm hover:bg-white/20 transition-all"
            onClick={retry}
          >
            <RefreshCw size={14} />
            Retry
          </button>
        </div>
      )}

      {!hideControls && !isMiniPip && state.loadState === 'ready' && !state.isPlaying && state.showControls && (
        <button
          className="absolute inset-0 flex items-center justify-center z-10 pointer-events-auto"
          onClick={togglePlay}
          tabIndex={-1}
        >
          <div className="w-16 h-16 rounded-full bg-black/60 border border-white/20 flex items-center justify-center hover:bg-black/70 transition-all">
            <Play size={30} fill="white" className="text-white ml-1" />
          </div>
        </button>
      )}

      {!hideControls && !isMiniPip && <div
        className={`absolute bottom-6 left-1/2 -translate-x-1/2 w-[calc(100%-3rem)] max-w-4xl z-20 transition-opacity duration-300 ${
          state.showControls ? 'opacity-100' : 'opacity-0 pointer-events-none'
        }`}
        onClick={(e) => e.stopPropagation()}
        onDoubleClick={(e) => e.stopPropagation()}
      >
        <div className={`relative flex flex-col gap-2.5 ${uiTheme.barClass}`}>
          <div
            ref={progressBarRef}
            className="relative w-full cursor-pointer group/seek"
            style={{ paddingBlock: '8px', marginBlock: '-8px', boxSizing: 'content-box' }}
            onMouseDown={handleProgressMouseDown}
          >
            {/* 3-layer progress track: dark unbuffered base -> light encoded/buffered -> accent/nyan played */}
            <div
              className={`absolute top-1/2 -translate-y-1/2 left-0 right-0 rounded-full bg-white/15 overflow-hidden pointer-events-none ${
                playerSettings.progressIndicator === 'nyan' ? 'h-1.5' : 'h-1'
              }`}
            >
              <div
                className="absolute inset-y-0 left-0 rounded-full bg-white/45 transition-all duration-150"
                style={{ width: `${bufferedPct}%` }}
              />
              <div
                className="relative h-full rounded-full transition-all duration-75"
                style={{
                  width: `${effectivePct}%`,
                  background:
                    playerSettings.progressIndicator === 'nyan'
                      ? 'linear-gradient(90deg, #ff0044, #ff9900, #ffee00, #33dd00, #0099ff, #9933ff)'
                      : accentTheme.gradient,
                  boxShadow:
                    playerSettings.progressIndicator === 'glow'
                      ? `0 0 10px ${accentTheme.thumb}`
                      : undefined,
                }}
              />
            </div>
            {playerSettings.progressIndicator === 'nyan' ? (
              <img
                src="/nyan-cat-progress.gif"
                alt=""
                draggable={false}
                className="absolute top-1/2 -translate-y-1/2 h-7 w-auto object-contain pointer-events-none select-none z-10 drop-shadow-[0_2px_6px_rgba(0,0,0,0.8)]"
                style={{ left: `calc(${effectivePct}% - 16px)` }}
              />
            ) : (
              <div
                className={`absolute top-1/2 -translate-y-1/2 w-3.5 h-3.5 rounded-full ring-2 ring-white shadow-lg transition-opacity pointer-events-none ${
                  playerSettings.progressIndicator === 'glow'
                    ? 'opacity-100'
                    : 'opacity-0 group-hover/seek:opacity-100'
                }`}
                style={{
                  left: `calc(${effectivePct}% - 7px)`,
                  backgroundColor: accentTheme.thumb,
                  boxShadow:
                    playerSettings.progressIndicator === 'glow'
                      ? `0 0 12px ${accentTheme.thumb}`
                      : undefined,
                }}
              />
            )}
          </div>
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-1.5">
              <button
                className={`p-1.5 transition-all ${uiTheme.buttonClass}`}
                onClick={() => seek(-seekStep)}
                title={`Back ${seekStep}s`}
              >
                <SkipBack size={15} />
              </button>
              <button
                className={`w-9 h-9 rounded-full flex items-center justify-center transition-all ${uiTheme.playButtonClass}`}
                onClick={togglePlay}
                title={state.isPlaying ? 'Pause' : 'Play'}
              >
                {state.isPlaying
                  ? <Pause size={16} />
                  : <Play size={16} className="ml-0.5" />}
              </button>
              <button
                className={`p-1.5 transition-all ${uiTheme.buttonClass}`}
                onClick={() => seek(seekStep)}
                title={`Forward ${seekStep}s`}
              >
                <SkipForward size={15} />
              </button>
              <span className="text-[11px] text-white/50 font-mono tabular-nums px-1">
                {formatDuration(state.currentTime)}
                <span className="text-white/25 mx-0.5">/</span>
                {formatDuration(state.duration)}
              </span>
            </div>

            <div className="flex items-center gap-1.5">
              {playerSettings.actionsOrder.map((actionId) => {
                switch (actionId) {
                  case 'volume':
                    return (
                      <div key="volume" className="flex items-center gap-1 group/vol">
                        <button
                          className={`p-1.5 transition-all ${uiTheme.buttonClass}`}
                          onClick={toggleMute}
                          title={isMuted ? 'Unmute' : 'Mute'}
                        >
                          {isMuted || effectiveVolume === 0 ? <VolumeX size={15} /> : <Volume2 size={15} />}
                        </button>
                        <input
                          type="range"
                          min={0}
                          max={1}
                          step={0.02}
                          value={effectiveVolume}
                          onChange={(e) => handleVolumeChange(parseFloat(e.target.value))}
                          className="w-0 group-hover/vol:w-20 transition-all duration-200 cursor-pointer accent-violet-400 h-1 opacity-0 group-hover/vol:opacity-100"
                          title="Volume"
                        />
                      </div>
                    );
                  case 'speed':
                    return (
                      <div key="speed" className="relative">
                        <button
                          className={`px-2 py-1 text-[11px] font-mono transition-all ${uiTheme.buttonClass}`}
                          onClick={() => dispatch({ type: 'TOGGLE_SPEED_MENU' })}
                          title="Playback speed"
                        >
                          {playbackRate}×
                        </button>
                        {state.showSpeedMenu && (
                          <div className="absolute bottom-full right-0 mb-2 min-w-[64px] bg-[#1a1b26] border border-white/10 rounded-xl py-1.5 shadow-2xl overflow-hidden z-30">
                            {SPEED_OPTIONS.map((rate) => (
                              <button
                                key={rate}
                                className={`w-full text-left px-3 py-1 text-xs font-mono transition-colors ${
                                  playbackRate === rate
                                    ? `${accentTheme.text} ${accentTheme.activeBg}`
                                    : 'text-white/60 hover:text-white hover:bg-white/8'
                                }`}
                                onClick={() => handleSpeedChange(rate)}
                              >
                                {rate}×
                              </button>
                            ))}
                          </div>
                        )}
                      </div>
                    );
                  case 'rotate':
                    return (
                      <button
                        key="rotate"
                        className={`p-1.5 transition-all ${uiTheme.buttonClass}`}
                        onClick={rotateClockwise}
                        title="Rotate 90°"
                      >
                        <RotateCw size={15} />
                      </button>
                    );
                  case 'pip':
                    return (
                      <button
                        key="pip"
                        className={`p-1.5 transition-all hover:bg-white/10 ${
                          state.isPiP || isMiniPip ? accentTheme.text : uiTheme.buttonClass
                        }`}
                        onClick={togglePiP}
                        title="Picture-in-Picture (P)"
                      >
                        <PictureInPicture2 size={15} />
                      </button>
                    );
                  case 'settings':
                    return (
                      <div key="settings" className="relative">
                        <button
                          className={`p-1.5 transition-all ${
                            showPlayerSettings ? accentTheme.text : uiTheme.buttonClass
                          }`}
                          onClick={() => setShowPlayerSettings((v) => !v)}
                          title="Player Settings"
                        >
                          <SlidersHorizontal size={15} />
                        </button>
                        {showPlayerSettings && (
                          <div className="absolute bottom-full right-0 mb-2 w-72 max-h-[70vh] overflow-y-auto bg-[#1a1b26]/95 backdrop-blur-xl border border-white/10 rounded-2xl p-3.5 shadow-2xl flex flex-col gap-3 z-30">
                            <div className="flex items-center justify-between">
                              <span className="text-xs font-medium text-white/90">Player Settings</span>
                              <button
                                className="text-white/40 hover:text-white transition-colors"
                                onClick={() => setShowPlayerSettings(false)}
                              >
                                <X size={13} />
                              </button>
                            </div>

                            <label className="flex items-center justify-between text-xs text-white/75 cursor-pointer">
                              <span>Auto-play on open</span>
                              <input
                                type="checkbox"
                                checked={playerSettings.autoPlay}
                                onChange={(e) => playerSettings.setAutoPlay(e.target.checked)}
                                className="accent-purple-500 cursor-pointer"
                              />
                            </label>

                            <label className="flex items-center justify-between text-xs text-white/75 cursor-pointer">
                              <span>Loop playback</span>
                              <input
                                type="checkbox"
                                checked={playerSettings.loop}
                                onChange={(e) => playerSettings.setLoop(e.target.checked)}
                                className="accent-purple-500 cursor-pointer"
                              />
                            </label>

                            <div className="flex items-center justify-between gap-2 text-xs text-white/75">
                              <span>UI Style</span>
                              <Dropdown
                                compact
                                className="w-36"
                                value={playerSettings.uiStyle}
                                onChange={(v) => playerSettings.setUiStyle(v as PlayerUiStyle)}
                                options={[
                                  { value: 'default', label: 'Prism Dark' },
                                  { value: 'glass', label: 'Glassmorphism' },
                                  { value: 'material', label: 'Material You' },
                                  { value: 'minimal', label: 'Minimal' },
                                  { value: 'cinema', label: 'Cinema Pill' },
                                ]}
                              />
                            </div>

                            <div className="flex items-center justify-between gap-2 text-xs text-white/75">
                              <span>Progress indicator</span>
                              <Dropdown
                                compact
                                className="w-36"
                                value={playerSettings.progressIndicator}
                                onChange={(v) =>
                                  playerSettings.setProgressIndicator(v as PlayerProgressIndicator)
                                }
                                options={[
                                  { value: 'dot', label: 'Classic Dot' },
                                  { value: 'glow', label: 'Neon Glow' },
                                  { value: 'nyan', label: 'Nyan Cat GIF' },
                                ]}
                              />
                            </div>

                            <div className="flex items-center justify-between gap-2 text-xs text-white/75">
                              <span>Skip step</span>
                              <div className="flex items-center gap-1">
                                {[5, 10, 15, 30].map((sec) => (
                                  <button
                                    key={sec}
                                    className={`px-1.5 py-0.5 rounded text-[11px] font-mono transition-colors ${
                                      playerSettings.seekStepSeconds === sec
                                        ? `${accentTheme.text} ${accentTheme.activeBg}`
                                        : 'text-white/50 hover:text-white hover:bg-white/10'
                                    }`}
                                    onClick={() => playerSettings.setSeekStepSeconds(sec)}
                                  >
                                    {sec}s
                                  </button>
                                ))}
                              </div>
                            </div>

                            <div className="flex items-center justify-between gap-2 text-xs text-white/75">
                              <span>Stream quality</span>
                              <Dropdown
                                compact
                                className="w-36"
                                value={playerSettings.playbackQuality}
                                onChange={(v) =>
                                  playerSettings.setPlaybackQuality(v as PlayerPlaybackQuality)
                                }
                                options={[
                                  { value: 'auto', label: 'Auto (1080p)' },
                                  { value: '1080p', label: '1080p' },
                                  { value: '720p', label: '720p' },
                                ]}
                              />
                            </div>

                            <div className="flex items-center justify-between gap-2 text-xs text-white/75">
                              <span>Accent color</span>
                              <div className="flex items-center gap-1.5">
                                {(Object.keys(PLAYER_ACCENT_THEMES) as PlayerAccentColor[]).map((c) => (
                                  <button
                                    key={c}
                                    title={c}
                                    className={`w-4 h-4 rounded-full transition-transform ${
                                      playerSettings.accentColor === c
                                        ? 'ring-2 ring-white scale-110'
                                        : 'opacity-70 hover:opacity-100'
                                    }`}
                                    style={{ backgroundColor: PLAYER_ACCENT_THEMES[c].swatch }}
                                    onClick={() => playerSettings.setAccentColor(c)}
                                  />
                                ))}
                              </div>
                            </div>

                            <div className="border-t border-white/10 pt-2.5 flex flex-col gap-1.5">
                              <div className="flex items-center justify-between">
                                <span className="text-[11px] text-white/70">Button order</span>
                                <button
                                  type="button"
                                  onClick={playerSettings.resetActionsOrder}
                                  className="text-[10px] text-white/45 hover:text-white flex items-center gap-1 transition-colors"
                                  title="Reset button order"
                                >
                                  <RotateCcw size={10} />
                                  Reset
                                </button>
                              </div>
                              <div className="flex flex-col gap-1">
                                {playerSettings.actionsOrder.map((id: PlayerActionId, idx: number) => (
                                  <div
                                    key={id}
                                    className="flex items-center justify-between px-2 py-1 rounded-lg bg-white/5 text-[11px] text-white/80"
                                  >
                                    <span>{PLAYER_ACTION_LABELS[id]}</span>
                                    <div className="flex items-center gap-1">
                                      <button
                                        type="button"
                                        disabled={idx === 0}
                                        onClick={() => {
                                          const next = [...playerSettings.actionsOrder];
                                          [next[idx - 1], next[idx]] = [next[idx], next[idx - 1]];
                                          playerSettings.setActionsOrder(next);
                                        }}
                                        className="p-0.5 rounded hover:bg-white/10 disabled:opacity-25"
                                        title="Move left"
                                      >
                                        <ChevronLeft size={12} />
                                      </button>
                                      <button
                                        type="button"
                                        disabled={idx === playerSettings.actionsOrder.length - 1}
                                        onClick={() => {
                                          const next = [...playerSettings.actionsOrder];
                                          [next[idx], next[idx + 1]] = [next[idx + 1], next[idx]];
                                          playerSettings.setActionsOrder(next);
                                        }}
                                        className="p-0.5 rounded hover:bg-white/10 disabled:opacity-25"
                                        title="Move right"
                                      >
                                        <ChevronRight size={12} />
                                      </button>
                                    </div>
                                  </div>
                                ))}
                              </div>
                            </div>
                          </div>
                        )}
                      </div>
                    );
                  case 'fullscreen':
                    return (
                      <button
                        key="fullscreen"
                        className={`p-1.5 transition-all ${uiTheme.buttonClass}`}
                        onClick={toggleFullscreen}
                        title={state.isFullscreen ? 'Exit fullscreen' : 'Fullscreen'}
                      >
                        {state.isFullscreen ? <Minimize size={15} /> : <Maximize size={15} />}
                      </button>
                    );
                }
              })}
            </div>
          </div>
        </div>
      </div>}
    </div>
  );
};
