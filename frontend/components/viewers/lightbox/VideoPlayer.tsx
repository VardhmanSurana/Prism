import React, { useRef, useEffect, useCallback, useReducer, useState } from 'react';
import {
  Play, Pause, Volume2, VolumeX,
  Maximize, Minimize, PictureInPicture2,
  SkipBack, SkipForward, AlertCircle, RefreshCw, RotateCw,
} from 'lucide-react';
import { resolveUrl, API_BASE, withMediaToken } from '@/constants';
import { VideoPlayerProps } from './types';
import { formatDuration } from '@/utils/formatDuration';
import { useVideoPlayerStore } from '@/store/videoPlayerStore';

// ─── Constants ───────────────────────────────────────────────────────────────

const SPEED_OPTIONS = [0.25, 0.5, 0.75, 1, 1.25, 1.5, 2];
const CONTROLS_HIDE_DELAY_MS = 3000;
// Proxy encode polling cadence. The encode is async server-side (ffmpeg on
// the blocking pool); a 4K→720p transcode of a long clip can take minutes,
// so the overall budget is generous but finite.
const PROXY_POLL_INTERVAL_MS = 2000;
const PROXY_POLL_TIMEOUT_MS = 15 * 60 * 1000;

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
  const [errorReason, setErrorReason] = useState<'codec' | 'transcode' | 'stall' | null>(null);
  const [reloadNonce, setReloadNonce] = useState(0);
  const retriedWithTranscodeRef = useRef(false);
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
  const onEndedPropRef = useRef(onEndedProp);
  onEndedPropRef.current = onEndedProp;
  const autoPlayRef = useRef(autoPlay);
  autoPlayRef.current = autoPlay;

  // Probe-driven source model: start optimistic with the original file (the
  // overwhelming majority are browser-friendly H.264 MP4s) and swap to a
  // server-generated H.264/AAC proxy when /probe — or a media error — says
  // this platform cannot decode the original. The `r=` attempt counter makes
  // every retry a fresh URL so the element reliably reloads.
  const nativeSrc = resolveUrl(`local://${photo.path}`);
  const [activeSrc, setActiveSrc] = useState<string>(nativeSrc);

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
   * Requests an H.264/AAC browser proxy from the backend and swaps playback
   * to it once the async encode completes. The backend reuses an already
   * materialised proxy instantly. All failure modes land in the error state.
   */
  const startProxyFlow = useCallback(
    (seq: number) => {
      stopProxyPolling();
      retriedWithTranscodeRef.current = true;
      extendedTimeoutRef.current = true;
      setIsConverting(true);
      setErrorReason('transcode');
      setActiveSrc('');

      const applyProxy = (proxyPath: string) => {
        if (seq !== loadSeqRef.current) return;
        lastProxyPathRef.current = proxyPath;
        stopProxyPolling();
        setIsConverting(false);
        setErrorReason(null);
        dispatch({ type: 'RETRY' });
        setActiveSrc(withAttempt(streamUrlFor(proxyPath)));
      };

      const fail = (detail: string) => {
        if (seq !== loadSeqRef.current) return;
        console.error(`[VideoPlayer] Proxy flow failed — ${detail}`);
        stopProxyPolling();
        setIsConverting(false);
        setErrorReason('transcode');
        dispatch({ type: 'ERROR' });
      };

      const poll = (jobId: string) => {
        const startedAt = Date.now();
        pollIntervalRef.current = setInterval(async () => {
          try {
            const res = await fetch(`${API_BASE}/api/v1/nle/clips/proxy/${jobId}`);
            const j = await res.json();
            if (j.status === 'ready' && j.proxy_path) {
              applyProxy(j.proxy_path);
            } else if (j.status === 'error' || j.status === 'not_found') {
              fail(`proxy job ${j.status}${j.error ? `: ${j.error}` : ''}`);
            } else if (Date.now() - startedAt > PROXY_POLL_TIMEOUT_MS) {
              fail('proxy encode timed out');
            }
          } catch (e) {
            fail(`proxy poll error: ${e}`);
          }
        }, PROXY_POLL_INTERVAL_MS);
      };

      fetch(`${API_BASE}/api/v1/nle/clips/proxy`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          source_path: photo.path,
          // Full-res originals down to 1080p keep detail on big screens; the
          // usual case gets a snappy 720p encode.
          target_height: photo.height >= 2160 ? 1080 : 720,
        }),
      })
        .then(async (res) => {
          const j = await res.json().catch(() => ({}));
          if (!res.ok) return fail(j?.message ?? `proxy request failed (HTTP ${res.status})`);
          if (j.status === 'ready' && j.proxy_path) return applyProxy(j.proxy_path);
          if (j.status === 'processing' && j.job_id) return poll(j.job_id);
          if (j.status === 'skipped') return fail('FFmpeg is not available on this host');
          return fail(`unexpected proxy status: ${j.status}`);
        })
        .catch((e) => fail(`proxy request error: ${e}`));
    },
    [photo.path, photo.height, stopProxyPolling, streamUrlFor, withAttempt],
  );
  const effectivePct =
    dragPct !== null
      ? dragPct
      : state.duration > 0
      ? (state.currentTime / state.duration) * 100
      : 0;
  // HTML5 <video> elements in modern browsers natively auto-rotate videos according
  // to MP4 display matrix metadata. Transcoded/HLS videos have rotation baked into
  // frames by FFmpeg. Applying photo.rotation via CSS transform causes double rotation
  // (video displayed sideways/upside down). CSS transform is strictly for manual user rotation.
  const effectiveRotation = manualRotation % 360;
  const isQuarterTurn = effectiveRotation === 90 || effectiveRotation === 270;
  const videoTransform = effectiveRotation !== 0 ? `rotate(${effectiveRotation}deg)` : undefined;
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
    extendedTimeoutRef.current = false;
    setIsConverting(false);
    setErrorReason(null);

    // Photo changed: forget the previous photo's proxy so a stale cutout of
    // some other file is never played. A manual retry (same path) reuses a
    // proxy that already succeeded instead of re-fetching the known-bad
    // original.
    if (probedPathRef.current !== photo.path) {
      probedPathRef.current = photo.path;
      lastProxyPathRef.current = null;
    }

    if (lastProxyPathRef.current) {
      setActiveSrc(withAttempt(streamUrlFor(lastProxyPathRef.current)));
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
        if (!info.browser_compatible) {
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
  }, [photo.path, reloadNonce, nativeSrc, startProxyFlow, stopProxyPolling, streamUrlFor, withAttempt]);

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
      dispatch({ type: 'METADATA_LOADED', duration: v.duration });
      if (autoPlayRef.current) {
        v.play().catch((err) => {
          console.warn(`[VideoPlayer] autoplay rejected: ${err.message}`);
        });
      }
    };

    const onCanPlay = () => {
      if (loadingTimeoutRef.current) clearTimeout(loadingTimeoutRef.current);
      if (stallTimeoutRef.current) clearTimeout(stallTimeoutRef.current);
      console.log(
        `[VideoPlayer] canplay — duration=${v.duration} readyState=${v.readyState}`
      );
      dispatch({ type: 'CAN_PLAY', duration: v.duration });
    };
    const onDurationChange = () => {
      console.log(
        `[VideoPlayer] durationchange — duration=${v.duration} ` +
        `(${isFinite(v.duration) ? v.duration.toFixed(2) + 's' : 'non-finite'})`
      );
      if (isFinite(v.duration) && v.duration > 0) {
        dispatch({ type: 'DURATION_CHANGE', duration: v.duration });
      }
    };
    const onTimeUpdate = () => {
      if (!seekDragRef.current) dispatch({ type: 'TIME_UPDATE', currentTime: v.currentTime });
    };

    const onPlay  = () => {
      console.log(`[VideoPlayer] playing — currentTime=${v.currentTime.toFixed(2)}s`);
      dispatch({ type: 'PLAYING' });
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
    v.paused ? v.play().catch(() => {}) : v.pause();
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
    document.fullscreenElement ? document.exitFullscreen() : c.requestFullscreen();
  }, []);

  /** Toggles Picture-in-Picture for the video element. */
  const togglePiP = useCallback(async () => {
    const v = videoRef.current;
    if (!v) return;
    try {
      document.pictureInPictureElement
        ? await document.exitPictureInPicture()
        : await v.requestPictureInPicture();
    } catch (err) {
      if (err instanceof Error && !err.message.includes('exit')) {
        console.warn(`[VideoPlayer] PiP failed: ${err.message}`);
      }
    }
  }, []);

  /** Rotates the video 90° clockwise (CSS only). */
  const rotateClockwise = useCallback(() => {
    setManualRotation((prev) => (prev + 90) % 360);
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
      if (bar && videoRef.current && isFinite(videoRef.current.duration)) {
        const p = calcPct(ev, bar);
        videoRef.current.currentTime = p * videoRef.current.duration;
      }
      setDragPct(null);
      window.removeEventListener('mousemove', onMove);
      window.removeEventListener('mouseup', onUp);
    };

    window.addEventListener('mousemove', onMove);
    window.addEventListener('mouseup', onUp);
  }, []);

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
            seek(-5);
            showControlsNow();
          }
          break;
        case 'ArrowRight':
          if (e.shiftKey) {
            e.preventDefault();
            seek(5);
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
        case 'Escape':
          if (document.fullscreenElement) {
            document.exitFullscreen();
          } else {
            onClose?.();
          }
          break;
      }
    };

    window.addEventListener('keydown', handleKey);
    return () => window.removeEventListener('keydown', handleKey);
  }, [hideControls, togglePlay, seek, toggleMute, toggleFullscreen, handleVolumeChange, rotateClockwise, onClose,
      showControlsNow]);

  // ── Render ────────────────────────────────────────────────────────────────

  const effectiveVolume = isMuted ? 0 : volume;

  return (
    <div
      ref={containerRef}
      className="absolute inset-0 flex items-center justify-center bg-black select-none"
      onMouseMove={showControlsNow}
      onMouseLeave={() => state.isPlaying && dispatch({ type: 'HIDE_CONTROLS' })}
    >
      <video
        ref={videoRef}
        src={activeSrc || undefined}
        className="w-full h-full object-contain transition-transform duration-200"
        style={videoStyle}
        playsInline
        preload="metadata"
        crossOrigin="anonymous"
        onClick={togglePlay}
        onDoubleClick={toggleFullscreen}
      />

      {state.loadState === 'loading' && (
        <div className="absolute inset-0 pointer-events-none">
          <img
            src={resolveUrl(`/api/v1/photos/${photo.id}/thumbnail?size=400`)}
            className="w-full h-full object-contain"
            alt=""
          />
          <div className="absolute top-4 right-4 flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-black/70 border border-white/10">
            <div className="w-1.5 h-1.5 rounded-full bg-blue-400 animate-pulse" />
            <span className="text-[10px] text-white/60 tracking-wide">
              {isConverting ? 'Converting…' : 'Fetching data'}
            </span>
          </div>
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

      {!hideControls && state.loadState === 'ready' && !state.isPlaying && state.showControls && (
        <button
          className="absolute inset-0 flex items-center justify-center z-10 pointer-events-auto"
          onClick={togglePlay}
          tabIndex={-1}
        >
          <div className="w-16 h-16 rounded-2xl bg-black/60 border border-white/20 flex items-center justify-center hover:bg-black/70 transition-all">
            <Play size={30} fill="white" className="text-white ml-1" />
          </div>
        </button>
      )}

      {!hideControls && <div
        className={`absolute bottom-6 left-1/2 -translate-x-1/2 w-[calc(100%-3rem)] max-w-4xl z-20 transition-opacity duration-300 ${
          state.showControls ? 'opacity-100' : 'opacity-0 pointer-events-none'
        }`}
        onClick={(e) => e.stopPropagation()}
        onDoubleClick={(e) => e.stopPropagation()}
      >
        <div className="relative px-4 py-3 bg-[#1d1b1a] border border-white/10 rounded-2xl flex flex-col gap-2.5 shadow-2xl">
          <div
            ref={progressBarRef}
            className="relative w-full cursor-pointer group/seek"
            style={{ paddingBlock: '8px', marginBlock: '-8px', boxSizing: 'content-box' }}
            onMouseDown={handleProgressMouseDown}
          >
            <div className="absolute top-1/2 -translate-y-1/2 left-0 right-0 h-1 rounded-full bg-white/20 overflow-hidden pointer-events-none">
              <div
                className="h-full rounded-full transition-all duration-75"
                style={{
                  width: `${effectivePct}%`,
                  background: 'linear-gradient(90deg, #818cf8, #a78bfa)',
                }}
              />
            </div>
            <div
              className="absolute top-1/2 -translate-y-1/2 w-3.5 h-3.5 rounded-full bg-white shadow-lg opacity-0 group-hover/seek:opacity-100 transition-opacity pointer-events-none"
              style={{ left: `calc(${effectivePct}% - 7px)` }}
            />
          </div>
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-1.5">
              <button
                className="p-1.5 rounded-lg text-white/60 hover:text-white hover:bg-white/10 transition-all"
                onClick={() => seek(-10)}
                title="Back 10s"
              >
                <SkipBack size={15} />
              </button>
              <button
                className="p-2 rounded-xl bg-white/10 border border-white/15 text-white hover:bg-white/20 transition-all"
                onClick={togglePlay}
                title={state.isPlaying ? 'Pause' : 'Play'}
              >
                {state.isPlaying
                  ? <Pause size={16} />
                  : <Play size={16} className="ml-0.5" />}
              </button>
              <button
                className="p-1.5 rounded-lg text-white/60 hover:text-white hover:bg-white/10 transition-all"
                onClick={() => seek(10)}
                title="Forward 10s"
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
              <div className="flex items-center gap-1 group/vol">
                <button
                  className="p-1.5 rounded-lg text-white/60 hover:text-white hover:bg-white/10 transition-all"
                  onClick={toggleMute}
                  title={isMuted ? 'Unmute' : 'Mute'}
                >
                  {isMuted || effectiveVolume === 0
                    ? <VolumeX size={15} />
                    : <Volume2 size={15} />}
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
              <div className="relative">
                <button
                  className="px-2 py-1 rounded-lg text-[11px] font-mono text-white/60 hover:text-white hover:bg-white/10 transition-all"
                  onClick={() => dispatch({ type: 'TOGGLE_SPEED_MENU' })}
                  title="Playback speed"
                >
                  {playbackRate}×
                </button>
                {state.showSpeedMenu && (
                  <div className="absolute bottom-full right-0 mb-2 min-w-[64px] bg-[#1a1b26] border border-white/10 rounded-xl py-1.5 shadow-2xl overflow-hidden">
                    {SPEED_OPTIONS.map((rate) => (
                      <button
                        key={rate}
                        className={`w-full text-left px-3 py-1 text-xs font-mono transition-colors ${
                          playbackRate === rate
                            ? 'text-violet-400 bg-violet-500/10'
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

              <button
                className="p-1.5 rounded-lg text-white/60 hover:text-white hover:bg-white/10 transition-all"
                onClick={rotateClockwise}
                title="Rotate 90°"
              >
                <RotateCw size={15} />
              </button>
              {'pictureInPictureEnabled' in document && (
                <button
                  className={`p-1.5 rounded-lg transition-all hover:bg-white/10 ${
                    state.isPiP ? 'text-violet-400' : 'text-white/60 hover:text-white'
                  }`}
                  onClick={togglePiP}
                  title="Picture-in-Picture"
                >
                  <PictureInPicture2 size={15} />
                </button>
              )}
              <button
                className="p-1.5 rounded-lg text-white/60 hover:text-white hover:bg-white/10 transition-all"
                onClick={toggleFullscreen}
                title={state.isFullscreen ? 'Exit fullscreen' : 'Fullscreen'}
              >
                {state.isFullscreen ? <Minimize size={15} /> : <Maximize size={15} />}
              </button>
            </div>
          </div>
        </div>
      </div>}
    </div>
  );
};
