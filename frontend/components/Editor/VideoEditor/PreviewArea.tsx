import React, { useRef, useCallback, useState, useEffect, useMemo, useLayoutEffect } from 'react';
import type { Clip, Keyframe, Track, ClipEffects, ClipTransform } from '@/types/nle';
import { DEFAULT_EFFECTS, DEFAULT_TRANSFORM, isDefaultEffects } from '@/types/nle';
import { evaluateKeyframes } from '@/lib/keyframes';
import { WebGLVideoRenderer } from '@/lib/videoShaderMapper';
import { useAudioMixer } from '@/hooks/useAudioMixer';
import { VideoFrameDecoder } from '@/utils/videoFrameDecoder';
import { API_BASE, withMediaToken } from '@/constants';
import { formatTimecode } from './editorUtils';
import { Dropdown } from '@/components/ui/Dropdown';
import { ColorScopesPanel } from './ColorScopesPanel';
import { calculateRampedSourceTime } from '@/lib/speedRampUtils';
import { MulticamGrid } from './MulticamGrid';
import { useNLEStore } from '@/store/nleStore';
import {
  SkipBack,
  SkipForward,
  Play,
  Pause,
  LayoutGrid,
  Activity,
  Maximize2,
} from 'lucide-react';

const streamUrl = (p: string) =>
  withMediaToken(`${API_BASE}/api/v1/nle/stream?path=${encodeURIComponent(p)}`);

const clipMediaPath = (clip: Clip) =>
  clip.keyer?.enabled && clip.keyer.foregroundPath
    ? clip.keyer.foregroundPath
    : clip.proxyPath || clip.sourcePath;

const clipMattePath = (clip: Clip) =>
  clip.keyer?.enabled ? clip.keyer.mattePath : null;

const keyedMediaTime = (sourceTime: number, inPoint: number) =>
  Math.max(0, sourceTime - inPoint);

export interface PreviewAreaProps {
  sourcePath: string;
  proxyPath?: string;
  additionalClips?: Clip[];
  activeClip?: Clip;
  photoId: string | number;
  isPlaying: boolean;
  clipTimeOffset: number;
  clipKeyframes: Record<string, Keyframe[]>;
  clipEffects?: ClipEffects;
  clipTransform?: ClipTransform;
  clipSpeed?: number;
  clipInPoint?: number;
  compareMode: boolean;
  compareRatio: number;
  setCompareRatio: (v: number) => void;
  compareDragging: React.MutableRefObject<boolean>;
  onSeek: (time: number) => void;
  onPlay: () => void;
  onPause: () => void;
  duration: number;
  projectFps: number;
  tracks: Track[];
  projectWidth?: number;
  projectHeight?: number;
}

/**
 * PreviewArea - Renders preview area.
 */
export const PreviewArea: React.FC<PreviewAreaProps> = ({
  sourcePath, proxyPath, additionalClips, activeClip, photoId, isPlaying, clipTimeOffset, clipKeyframes,
  clipEffects, clipTransform, clipSpeed, clipInPoint,
  compareMode, compareRatio, setCompareRatio, compareDragging,
  onSeek, onPlay, onPause, duration, projectFps, tracks,
  projectWidth = 1920, projectHeight = 1080,
}) => {
  const videoRef = useRef<HTMLVideoElement>(null);
  const imageRef = useRef<HTMLImageElement>(null);
  const transitionVideoRef = useRef<HTMLVideoElement>(null);
  const matteVideoRef = useRef<HTMLVideoElement>(null);
  const transitionMatteRef = useRef<HTMLVideoElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const rendererRef = useRef<WebGLVideoRenderer | null>(null);
  const additionalVideoRefs = useRef<Map<string, HTMLVideoElement>>(new Map());
  const additionalMatteRefs = useRef<Map<string, HTMLVideoElement>>(new Map());
  const clipAudioEls = useRef<Map<string, HTMLVideoElement>>(new Map());

  const decodersRef = useRef<Map<string, VideoFrameDecoder>>(new Map());
  const [decodedFrame, setDecodedFrame] = useState<VideoFrame | null>(null);
  const [showScopes, setShowScopes] = useState(false);

  /**
   * isImagePath - Performs is image path.
   */
  const isImagePath = (p?: string) => !!p && /\.(jpg|jpeg|png|gif|webp|svg)$/i.test(p);

  /**
   * isMulticamMode - Performs is multicam mode.
   */
  const isMulticamMode = useNLEStore((s) => s.isMulticamMode);
  // Subscribed here rather than passed as a prop: playback advances the
  // playhead every frame, and the prop made the entire editor tree re-render.
  const playheadPosition = useNLEStore((s) => s.playheadPosition);
  /**
   * toggleMulticamMode - Performs toggle multicam mode.
   */
  const toggleMulticamMode = useNLEStore((s) => s.toggleMulticamMode);
  /**
   * switchMulticamAngle - Performs switch multicam angle.
   */
  const switchMulticamAngle = useNLEStore((s) => s.switchMulticamAngle);

  const targetSeekTimeRef = useRef<number | null>(null);
  const additionalSeekTargets = useRef<Map<string, number>>(new Map());
  const transitionSeekTarget = useRef<number | null>(null);

  const activeClipIdRef = useRef<string | null>(null);
  const transitionClipIdRef = useRef<string | null>(null);

  useEffect(() => {
    const map = clipAudioEls.current;
    const id = activeClip?.id ?? null;
    if (activeClipIdRef.current && activeClipIdRef.current !== id) {
      map.delete(activeClipIdRef.current);
    }
    if (id && videoRef.current) {
      map.set(id, videoRef.current);
      activeClipIdRef.current = id;
    }
  }, [activeClip?.id]);

  /**
   * getDecoder - Retrieves get decoder.
   */
  const getDecoder = useCallback((clipId: string, path: string) => {
    let decoder = decodersRef.current.get(clipId);
    if (!decoder) {
      decoder = new VideoFrameDecoder(path);
      decodersRef.current.set(clipId, decoder);
    }
    return decoder;
  }, []);

  useEffect(() => {
    return () => {
      decodersRef.current.forEach((d) => d.destroy());
      decodersRef.current.clear();
      setDecodedFrame((prev) => {
        prev?.close();
        return null;
      });
      const video = videoRef.current;
      if (video) {
        video.pause();
        video.removeAttribute('src');
        video.load();
      }
      const transition = transitionVideoRef.current;
      if (transition) {
        transition.pause();
        transition.removeAttribute('src');
        transition.load();
      }
    };
  }, []);

  useEffect(() => {
    if (isPlaying) {
      setDecodedFrame((prev) => {
        prev?.close();
        return null;
      });
      return;
    }

    const playheadFrame = Math.round(playheadPosition * projectFps);
    let activeClip: Clip | null = null;
    for (const track of tracks) {
      if (!track.visible || track.type !== 'video') continue;
      for (const clip of track.clips) {
        const clipStart = clip.startFrame;
        const clipEnd = clip.startFrame + clip.durationFrames;
        if (playheadFrame >= clipStart && playheadFrame < clipEnd) {
          activeClip = clip;
          break;
        }
      }
      if (activeClip) break;
    }

    if (!activeClip) return;

    // Keyed clips render the pre-rendered foreground plate with a matte video,
    // so the WebCodecs frame path is bypassed while a keyer is enabled.
    if (activeClip.keyer?.enabled) {
      setDecodedFrame((prev) => {
        prev?.close();
        return null;
      });
      return;
    }

    const clipStart = activeClip.startFrame / projectFps;
    const relativeTime = playheadPosition - clipStart;
    const speed = activeClip.speed ?? 1;
    const inPoint = activeClip.inPoint ?? 0;
    const sourceTime = calculateRampedSourceTime(
      activeClip.keyframes['speed'],
      speed,
      inPoint,
      relativeTime
    );

    const decoder = getDecoder(
      activeClip.id,
      withMediaToken(`${API_BASE}/api/v1/nle/stream?path=${encodeURIComponent(activeClip.proxyPath || activeClip.sourcePath)}`)
    );

    let active = true;
    decoder.getFrame(sourceTime).then((frame) => {
      if (!active) {
        frame?.close();
        return;
      }
      setDecodedFrame((prev) => {
        prev?.close();
        return frame;
      });
    });

    return () => {
      active = false;
    };
  }, [isPlaying, playheadPosition, projectFps, tracks, getDecoder]);

  const [localDuration, setLocalDuration] = useState(0);
  const videoDuration = duration || localDuration;

  useEffect(() => {
    if (canvasRef.current) {
      try {
        rendererRef.current = new WebGLVideoRenderer(canvasRef.current);
      } catch (e) {
        console.error('Failed to initialize WebGLVideoRenderer:', e);
      }
    }
    return () => {
      rendererRef.current?.destroy();
      rendererRef.current = null;
    };
  }, []);

  /**
   * transitionState - Performs transition state.
   */
  const transitionState = useMemo(() => {
    const playheadFrame = Math.round(playheadPosition * projectFps);
    for (const track of tracks) {
      if (track.type !== 'video') continue;
      const clips = track.clips;
      for (let i = 0; i < clips.length - 1; i++) {
        const clip = clips[i];
        const nextClip = clips[i + 1];
        if (!clip.transition) continue;
        const transitionDuration = clip.transition.duration;
        const transitionDurationFrames = Math.round(transitionDuration * projectFps);
        const clipEndFrame = clip.startFrame + clip.durationFrames;
        const transitionStartFrame = clipEndFrame - transitionDurationFrames;
        if (playheadFrame >= transitionStartFrame && playheadFrame < clipEndFrame) {
          const progress = (playheadFrame - transitionStartFrame) / transitionDurationFrames;
          return {
            active: true,
            type: clip.transition.type,
            progress: Math.max(0, Math.min(1, progress)),
            currentClip: clip,
            nextClip: nextClip,
          };
        }
      }
    }
    return { active: false };
  }, [tracks, playheadPosition, projectFps]);

  useEffect(() => {
    const map = clipAudioEls.current;
    const id = transitionState.nextClip?.id ?? null;
    if (transitionClipIdRef.current && transitionClipIdRef.current !== id) {
      map.delete(transitionClipIdRef.current);
    }
    if (id && transitionVideoRef.current) {
      map.set(id, transitionVideoRef.current);
      transitionClipIdRef.current = id;
    }
  }, [transitionState.nextClip?.id]);

  useAudioMixer(clipAudioEls.current, tracks, isPlaying, playheadPosition, projectFps);

  const sourceMediaPath = proxyPath || sourcePath;
  const mainKeyer =
    activeClip?.keyer?.enabled && !isImagePath(sourceMediaPath) ? activeClip.keyer : undefined;
  const path = mainKeyer?.foregroundPath || sourceMediaPath;
  const videoUrl = path ? streamUrl(path) : '';
  const matteUrl = mainKeyer ? streamUrl(mainKeyer.mattePath) : '';

  const kfTime = Math.max(0, playheadPosition - clipTimeOffset);

  const kfOpacity = clipKeyframes['opacity']?.length
    ? evaluateKeyframes(clipKeyframes['opacity'], kfTime)
    : undefined;
  const kfScaleX = clipKeyframes['scaleX']?.length
    ? evaluateKeyframes(clipKeyframes['scaleX'], kfTime)
    : undefined;
  const kfScaleY = clipKeyframes['scaleY']?.length
    ? evaluateKeyframes(clipKeyframes['scaleY'], kfTime)
    : undefined;
  const kfRotation = clipKeyframes['rotation']?.length
    ? evaluateKeyframes(clipKeyframes['rotation'], kfTime)
    : undefined;
  const kfX = clipKeyframes['x']?.length
    ? evaluateKeyframes(clipKeyframes['x'], kfTime)
    : undefined;
  const kfY = clipKeyframes['y']?.length
    ? evaluateKeyframes(clipKeyframes['y'], kfTime)
    : undefined;

  const baseTransform = clipTransform ?? DEFAULT_TRANSFORM;

  /**
   * currentTransform - Performs current transform.
   */
  const currentTransform = useMemo(() => {
    return {
      x: kfX ?? baseTransform.x,
      y: kfY ?? baseTransform.y,
      scaleX: kfScaleX ?? baseTransform.scaleX,
      scaleY: kfScaleY ?? baseTransform.scaleY,
      rotation: kfRotation ?? baseTransform.rotation,
      opacity: kfOpacity ?? baseTransform.opacity,
    };
  }, [kfOpacity, kfScaleX, kfScaleY, kfRotation, kfX, kfY, baseTransform]);

  /**
   * handleTimeUpdate - Handles time update.
   */
  const handleTimeUpdate = useCallback(() => {
    // During playback, the master clock (line ~592) drives playheadPosition.
    // Only write seek corrections when paused (scrubbing).
    // This avoids three time sources fighting each other.
  }, []);

  const effects = clipEffects ?? DEFAULT_EFFECTS;
  const hasEffectsApplied = !isDefaultEffects(effects);

  const containerRef = useRef<HTMLDivElement>(null);
  const [previewZoom, setPreviewZoom] = useState<'fit' | number>('fit');
  const [canvasDisplaySize, setCanvasDisplaySize] = useState<{ width: number; height: number } | null>(null);

  useLayoutEffect(() => {
    const container = containerRef.current;
    if (!container) return;

    /**
     * computeSize - Performs compute size.
     */
    const computeSize = () => {
      const containerWidth = container.clientWidth;
      const containerHeight = container.clientHeight;
      if (containerWidth === 0 || containerHeight === 0) return;

      const aspect = projectWidth / projectHeight;
      let displayWidth: number;
      let displayHeight: number;

      if (containerWidth / containerHeight > aspect) {
        displayHeight = containerHeight;
        displayWidth = displayHeight * aspect;
      } else {
        displayWidth = containerWidth;
        displayHeight = displayWidth / aspect;
      }

      setCanvasDisplaySize({ width: displayWidth, height: displayHeight });
    };

    computeSize();
    const ro = new ResizeObserver(computeSize);
    ro.observe(container);
    return () => ro.disconnect();
  }, [projectWidth, projectHeight]);

  /**
   * handleCompareMouseDown - Handles compare mouse down.
   */
  const handleCompareMouseDown = useCallback((e: React.MouseEvent) => {
    e.preventDefault();
    compareDragging.current = true;
    /**
     * onMove - Performs on move.
     */
    const onMove = (ev: MouseEvent) => {
      if (!compareDragging.current || !containerRef.current) return;
      const rect = containerRef.current.getBoundingClientRect();
      const x = (ev.clientX - rect.left) / rect.width;
      setCompareRatio(Math.max(0.05, Math.min(0.95, x)));
    };
    /**
     * onUp - Performs on up.
     */
    const onUp = () => {
      compareDragging.current = false;
      window.removeEventListener('mousemove', onMove);
      window.removeEventListener('mouseup', onUp);
    };
    window.addEventListener('mousemove', onMove);
    window.addEventListener('mouseup', onUp);
  }, [compareDragging, setCompareRatio]);

  /**
   * handleStepBack - Handles step back.
   */
  const handleStepBack = useCallback(() => {
    onSeek(Math.max(0, playheadPosition - 1 / projectFps));
  }, [playheadPosition, onSeek, projectFps]);

  /**
   * handleStepForward - Handles step forward.
   */
  const handleStepForward = useCallback(() => {
    onSeek(playheadPosition + 1 / projectFps);
  }, [playheadPosition, onSeek, projectFps]);

  /**
   * renderWebGL - Performs render web gl.
   */
  const renderWebGL = useCallback(() => {
    const renderer = rendererRef.current;
    const canvas = canvasRef.current;
    const isImage = isImagePath(path);
    const activeSource: HTMLVideoElement | HTMLImageElement | VideoFrame | null =
      isImage
        ? imageRef.current
        : (decodedFrame || videoRef.current);

    if (!renderer || !canvas || !activeSource) return;

    const mainMatte = mainKeyer ? matteVideoRef.current : null;

    if (canvas.width !== projectWidth || canvas.height !== projectHeight) {
      canvas.width = projectWidth;
      canvas.height = projectHeight;
    }

    renderer.clear();

    if (transitionState.active) {
      const p = transitionState.progress;
      const t = transitionState.type;
      const progress = p ?? 0;

      let baseOpacity = currentTransform.opacity;
      let baseTranslateX = currentTransform.x;
      let baseTranslateY = currentTransform.y;
      let baseScaleX = currentTransform.scaleX;
      let baseScaleY = currentTransform.scaleY;

      if (t === 'crossfade' || t === 'dissolve') {
        baseOpacity = (1 - progress) * currentTransform.opacity;
      } else if (t === 'zoom' || t === 'zoom-in') {
        baseOpacity = (1 - progress) * currentTransform.opacity;
        baseScaleX = currentTransform.scaleX * (1.0 + progress * 0.4);
        baseScaleY = currentTransform.scaleY * (1.0 + progress * 0.4);
      } else if (t === 'slide-left') {
        baseTranslateX = currentTransform.x - progress * projectWidth;
      } else if (t === 'slide-right') {
        baseTranslateX = currentTransform.x + progress * projectWidth;
      } else if (t === 'wipe-left') {
        baseTranslateX = currentTransform.x + progress * projectWidth;
      } else if (t === 'wipe-right') {
        baseTranslateX = currentTransform.x - progress * projectWidth;
      }

      const modifiedTransform = {
        ...currentTransform,
        opacity: baseOpacity,
        x: baseTranslateX,
        y: baseTranslateY,
        scaleX: baseScaleX,
        scaleY: baseScaleY,
      };

      renderer.render(activeSource, effects, modifiedTransform, projectWidth, projectHeight, undefined, false, mainMatte);

      const nextVideo = transitionVideoRef.current;
      if (nextVideo && transitionState.nextClip) {
        let nextOpacity = transitionState.nextClip.transform.opacity;
        let nextTranslateX = transitionState.nextClip.transform.x;
        let nextTranslateY = transitionState.nextClip.transform.y;
        let nextScaleX = transitionState.nextClip.transform.scaleX;
        let nextScaleY = transitionState.nextClip.transform.scaleY;

        if (t === 'crossfade' || t === 'dissolve') {
          nextOpacity = progress * transitionState.nextClip.transform.opacity;
        } else if (t === 'zoom' || t === 'zoom-in') {
          nextOpacity = progress * transitionState.nextClip.transform.opacity;
          nextScaleX = transitionState.nextClip.transform.scaleX * (0.7 + progress * 0.3);
          nextScaleY = transitionState.nextClip.transform.scaleY * (0.7 + progress * 0.3);
        } else if (t === 'slide-left') {
          nextTranslateX = transitionState.nextClip.transform.x + (1 - progress) * projectWidth;
        } else if (t === 'slide-right') {
          nextTranslateX = transitionState.nextClip.transform.x - (1 - progress) * projectWidth;
        } else if (t === 'wipe-left') {
          nextTranslateX = transitionState.nextClip.transform.x - (1 - progress) * projectWidth;
        } else if (t === 'wipe-right') {
          nextTranslateX = transitionState.nextClip.transform.x + (1 - progress) * projectWidth;
        }

        const nextModifiedTransform = {
          ...transitionState.nextClip.transform,
          opacity: nextOpacity,
          x: nextTranslateX,
          y: nextTranslateY,
          scaleX: nextScaleX,
          scaleY: nextScaleY,
        };

        const nextMatte =
          transitionState.nextClip.keyer?.enabled ? transitionMatteRef.current : null;

        renderer.render(
          nextVideo,
          transitionState.nextClip.effects || DEFAULT_EFFECTS,
          nextModifiedTransform,
          projectWidth,
          projectHeight,
          undefined,
          false,
          nextMatte
        );
      }
    } else {
      if (compareMode && hasEffectsApplied) {
        const splitX = compareRatio * projectWidth;
        const gl = canvas.getContext('webgl')!;

        gl.enable(gl.SCISSOR_TEST);

        gl.scissor(0, 0, splitX, projectHeight);
        renderer.render(activeSource, DEFAULT_EFFECTS, currentTransform, projectWidth, projectHeight, undefined, false, mainMatte);

        gl.scissor(splitX, 0, projectWidth - splitX, projectHeight);
        renderer.render(activeSource, effects, currentTransform, projectWidth, projectHeight, undefined, true, mainMatte);

        gl.disable(gl.SCISSOR_TEST);
      } else {
        renderer.render(activeSource, effects, currentTransform, projectWidth, projectHeight, undefined, false, mainMatte);
      }
    }

    if (additionalClips && additionalClips.length > 0) {
      additionalClips.forEach((clip) => {
        const videoEl = additionalVideoRefs.current.get(clip.id);
        if (videoEl) {
          const matteEl = clip.keyer?.enabled ? additionalMatteRefs.current.get(clip.id) : null;
          renderer.render(
            videoEl,
            clip.effects || DEFAULT_EFFECTS,
            clip.transform,
            projectWidth,
            projectHeight,
            undefined,
            false,
            matteEl
          );
        }
      });
    }
  }, [
    projectWidth, projectHeight, effects, currentTransform,
    transitionState, compareMode, compareRatio, hasEffectsApplied, additionalClips, decodedFrame, mainKeyer
  ]);

  useEffect(() => {
    const video = videoRef.current;
    if (video) {
      const relativeTime = playheadPosition - clipTimeOffset;
      const speed = clipSpeed ?? 1;
      const inPoint = clipInPoint ?? 0;
      const sourceTime = calculateRampedSourceTime(
        clipKeyframes['speed'],
        speed,
        inPoint,
        relativeTime
      );
      // Keyed foreground/matte streams are trimmed to the clip in-point.
      const mediaTime = mainKeyer ? keyedMediaTime(sourceTime, inPoint) : sourceTime;
      if (Math.abs(video.currentTime - mediaTime) > 0.05) {
        if (video.seeking) {
          targetSeekTimeRef.current = mediaTime;
        } else {
          video.currentTime = mediaTime;
        }
      }

      if (
        mainKeyer &&
        matteVideoRef.current &&
        Math.abs(matteVideoRef.current.currentTime - mediaTime) > 0.05
      ) {
        matteVideoRef.current.currentTime = mediaTime;
      }
    }

    if (additionalClips) {
      additionalClips.forEach((clip) => {
        const videoEl = additionalVideoRefs.current.get(clip.id);
        if (videoEl) {
          const clipStart = clip.startFrame / projectFps;
          const relativeTime = playheadPosition - clipStart;
          const speed = clip.speed ?? 1;
          const inPoint = clip.inPoint ?? 0;
          const sourceTime = calculateRampedSourceTime(
            clip.keyframes['speed'],
            speed,
            inPoint,
            relativeTime
          );
          const mediaTime = clip.keyer?.enabled ? keyedMediaTime(sourceTime, inPoint) : sourceTime;
          if (Math.abs(videoEl.currentTime - mediaTime) > 0.05) {
            if (videoEl.seeking) {
              additionalSeekTargets.current.set(clip.id, mediaTime);
            } else {
              videoEl.currentTime = mediaTime;
            }
          }

          const matteEl = clip.keyer?.enabled ? additionalMatteRefs.current.get(clip.id) : null;
          if (matteEl && Math.abs(matteEl.currentTime - mediaTime) > 0.05) {
            matteEl.currentTime = mediaTime;
          }
        }
      });
    }

    if (transitionState.active && transitionState.nextClip) {
      const nextVideo = transitionVideoRef.current;
      if (nextVideo) {
        const nextClipStart = transitionState.nextClip.startFrame / projectFps;
        const relativeTime = playheadPosition - nextClipStart;
        const speed = transitionState.nextClip.speed ?? 1;
        const inPoint = transitionState.nextClip.inPoint ?? 0;
        const sourceTime = calculateRampedSourceTime(
          transitionState.nextClip.keyframes['speed'],
          speed,
          inPoint,
          relativeTime
        );
        const nextKeyed = transitionState.nextClip.keyer?.enabled;
        const mediaTime = nextKeyed ? keyedMediaTime(sourceTime, inPoint) : sourceTime;
        if (Math.abs(nextVideo.currentTime - mediaTime) > 0.05) {
          if (nextVideo.seeking) {
            transitionSeekTarget.current = mediaTime;
          } else {
            nextVideo.currentTime = mediaTime;
          }
        }

        if (
          nextKeyed &&
          transitionMatteRef.current &&
          Math.abs(transitionMatteRef.current.currentTime - mediaTime) > 0.05
        ) {
          transitionMatteRef.current.currentTime = mediaTime;
        }
      }
    }
  }, [
    playheadPosition, clipTimeOffset, clipSpeed, clipInPoint, mainKeyer,
    additionalClips, transitionState, isPlaying, projectFps
  ]);

  useEffect(() => {
    const video = videoRef.current;
    if (!video) return;

    /**
     * handleSeeked - Handles seeked.
     */
    const handleSeeked = () => {
      if (!isPlaying) {
        renderWebGL();
      }
      if (targetSeekTimeRef.current !== null) {
        const nextTime = targetSeekTimeRef.current;
        targetSeekTimeRef.current = null;
        video.currentTime = nextTime;
      }
    };

    video.addEventListener('seeked', handleSeeked);
    return () => video.removeEventListener('seeked', handleSeeked);
  }, [renderWebGL, isPlaying]);

  useEffect(() => {
    const video = videoRef.current;
    if (!video) return;
    if (isPlaying) {
      video.play().catch(() => onPause());
    } else {
      video.pause();
    }
  }, [isPlaying, onPause]);

  // The matte stream must advance with the foreground plate during playback;
  // while paused it is positioned by the sync effect above.
  useEffect(() => {
    if (!mainKeyer) return;
    const matte = matteVideoRef.current;
    if (!matte) return;
    if (isPlaying) {
      matte.play().catch(() => {});
    } else {
      matte.pause();
    }
  }, [isPlaying, mainKeyer, matteUrl]);

  useEffect(() => {
    let frameId: number;
    /**
     * loop - Performs loop.
     */
    const loop = () => {
      renderWebGL();
      if (isPlaying) {
        frameId = requestAnimationFrame(loop);
      }
    };

    if (isPlaying) {
      frameId = requestAnimationFrame(loop);
    } else {
      renderWebGL();
    }

    return () => cancelAnimationFrame(frameId);
  }, [isPlaying, renderWebGL]);

  useEffect(() => {
    // During playback, the rAF loop (above) already calls renderWebGL every frame.
    // Only render here for paused-state changes (scrub, seek, effect/transform edits).
    if (!isPlaying) renderWebGL();
  }, [playheadPosition, renderWebGL, isPlaying]);

  // Master 60fps playhead clock during playback
  useEffect(() => {
    if (!isPlaying) return;

    let frameId: number;
    let lastTime = performance.now();

    /**
     * tick - Performs tick.
     */
    const tick = (now: number) => {
      const dt = (now - lastTime) / 1000;
      lastTime = now;

      if (dt > 0) {
        const currentPos = useNLEStore.getState().playheadPosition;
        const maxDuration = useNLEStore.getState().duration;
        const nextPos = currentPos + dt;

        if (maxDuration > 0 && nextPos >= maxDuration) {
          onSeek(maxDuration);
          onPause();
        } else {
          onSeek(nextPos);
          frameId = requestAnimationFrame(tick);
        }
      } else {
        frameId = requestAnimationFrame(tick);
      }
    };

    frameId = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frameId);
  }, [isPlaying, onSeek, onPause]);

  const isImage = isImagePath(path);

  return (
    <div className="relative w-full h-full flex flex-col bg-[#151312]">
      <div
        ref={containerRef}
        className="flex-1 w-full min-h-0 relative flex items-center justify-center overflow-hidden"
      >
        <canvas
          ref={canvasRef}
          data-nle-preview-canvas="true"
          className="block bg-black shadow-2xl"
          style={{
            width: canvasDisplaySize ? canvasDisplaySize.width : '100%',
            height: canvasDisplaySize ? canvasDisplaySize.height : '100%',
            transform: previewZoom === 'fit' ? undefined : `scale(${previewZoom / 100})`,
            transformOrigin: 'center center',
          }}
        />

        {compareMode && hasEffectsApplied && (
          <div
            className="absolute top-0 bottom-0 w-0.5 bg-[#e5a93c] cursor-ew-resize z-10 shadow-[0_0_8px_rgba(229,169,60,0.6)]"
            style={{ left: `${compareRatio * 100}%` }}
            onMouseDown={handleCompareMouseDown}
          >
            <div className="absolute top-1/2 -translate-y-1/2 -translate-x-1/2 w-6 h-6 bg-[#e5a93c] text-[#151312] rounded-full flex items-center justify-center shadow-lg font-bold">
              <svg className="w-3 h-3" fill="none" stroke="currentColor" viewBox="0 0 24 24">
                <path strokeLinecap="round" strokeLinejoin="round" strokeWidth={2.5} d="M8 9l4-4 4 4m0 6l-4 4-4-4" />
              </svg>
            </div>
          </div>
        )}

        {compareMode && hasEffectsApplied && (
          <>
            <span className="absolute top-2 left-2 text-[10px] text-white/70 bg-black/50 rounded px-1.5 py-0.5 z-10">
              Before
            </span>
            <span className="absolute top-2 right-2 text-[10px] text-white/70 bg-black/50 rounded px-1.5 py-0.5 z-10">
              After
            </span>
          </>
        )}

        <ColorScopesPanel
          sourceCanvasRef={canvasRef}
          isOpen={showScopes}
          onClose={() => setShowScopes(false)}
          isPlaying={isPlaying}
        />

        {isMulticamMode && (
          <MulticamGrid
            tracks={tracks}
            playheadPosition={playheadPosition}
            projectFps={projectFps}
            onSelectAngle={(angle) => switchMulticamAngle(angle, playheadPosition)}
            onClose={toggleMulticamMode}
          />
        )}
      </div>

      {isImage ? (
        <img
          ref={imageRef}
          src={videoUrl}
          crossOrigin="anonymous"
          className="hidden"
          onLoad={() => {
            console.log('[PreviewArea:img] Image loaded successfully:', videoUrl);
            renderWebGL();
          }}
          onError={(e) => {
            console.error('[PreviewArea:img] Error loading image from URL:', videoUrl, e);
          }}
        />
      ) : (
        <video
          ref={videoRef}
          src={videoUrl}
          preload="metadata"
          crossOrigin="anonymous"
          className="hidden"
          onLoadedMetadata={(e) => {
            console.log('[PreviewArea:video] Metadata loaded for video URL:', videoUrl);
            setLocalDuration(e.currentTarget.duration);
          }}
          onTimeUpdate={handleTimeUpdate}
          onEnded={onPause}
          onSeeked={() => {
            if (!isPlaying) renderWebGL();
          }}
          onError={(e) => {
            console.error('[PreviewArea:video] Error loading video from URL:', videoUrl, e);
          }}
        />
      )}

      {mainKeyer && (
        <video
          ref={matteVideoRef}
          src={matteUrl}
          preload="auto"
          crossOrigin="anonymous"
          className="hidden"
          muted
          playsInline
          onLoadedData={() => {
            if (!isPlaying) renderWebGL();
          }}
          onSeeked={() => {
            if (!isPlaying) renderWebGL();
          }}
          onError={(e) => {
            console.error('[PreviewArea:matte] Error loading matte from URL:', matteUrl, e);
          }}
        />
      )}

      {transitionState.active && transitionState.nextClip && (
        <video
          ref={transitionVideoRef}
          src={streamUrl(clipMediaPath(transitionState.nextClip))}
          preload="metadata"
          crossOrigin="anonymous"
          className="hidden"
          onSeeked={(e) => {
            if (!isPlaying) renderWebGL();
            if (transitionSeekTarget.current !== null) {
              const nextTime = transitionSeekTarget.current;
              transitionSeekTarget.current = null;
              e.currentTarget.currentTime = nextTime;
            }
          }}
          onTimeUpdate={(e) => {
            const nextClip = transitionState.nextClip;
            if (!nextClip) return;
            const nextClipStart = nextClip.startFrame / projectFps;
            const relativeTime = playheadPosition - nextClipStart;
            const speed = nextClip.speed ?? 1;
            const inPoint = nextClip.inPoint ?? 0;
            const sourceTime = calculateRampedSourceTime(
              nextClip.keyframes['speed'],
              speed,
              inPoint,
              relativeTime
            );
            const mediaTime = nextClip.keyer?.enabled
              ? keyedMediaTime(sourceTime, inPoint)
              : Math.max(0, sourceTime);
            if (Math.abs(e.currentTarget.currentTime - mediaTime) > 0.1) {
              e.currentTarget.currentTime = mediaTime;
            }
          }}
        />
      )}

      {transitionState.active && transitionState.nextClip?.keyer?.enabled && (
        <video
          ref={transitionMatteRef}
          src={streamUrl(transitionState.nextClip.keyer.mattePath)}
          preload="auto"
          crossOrigin="anonymous"
          className="hidden"
          muted
          playsInline
          onSeeked={() => {
            if (!isPlaying) renderWebGL();
          }}
        />
      )}

      {additionalClips?.map((clip) => (
        <video
          key={clip.id}
          ref={(el) => {
            if (el) {
              additionalVideoRefs.current.set(clip.id, el);
              clipAudioEls.current.set(clip.id, el);
            } else {
              additionalVideoRefs.current.delete(clip.id);
              clipAudioEls.current.delete(clip.id);
            }
          }}
          src={streamUrl(clipMediaPath(clip))}
          preload="metadata"
          crossOrigin="anonymous"
          className="hidden"
          onSeeked={(e) => {
            if (!isPlaying) renderWebGL();
            const pending = additionalSeekTargets.current.get(clip.id);
            if (pending !== undefined) {
              additionalSeekTargets.current.delete(clip.id);
              e.currentTarget.currentTime = pending;
            }
          }}
          onTimeUpdate={(e) => {
            const clipStart = clip.startFrame / projectFps;
            const relativeTime = playheadPosition - clipStart;
            const speed = clip.speed ?? 1;
            const inPoint = clip.inPoint ?? 0;
            const sourceTime = calculateRampedSourceTime(
              clip.keyframes['speed'],
              speed,
              inPoint,
              relativeTime
            );
            const mediaTime = clip.keyer?.enabled
              ? keyedMediaTime(sourceTime, inPoint)
              : Math.max(0, sourceTime);
            if (Math.abs(e.currentTarget.currentTime - mediaTime) > 0.1) {
              e.currentTarget.currentTime = mediaTime;
            }
          }}
        />
      ))}

      {additionalClips?.map((clip) =>
        clip.keyer?.enabled ? (
          <video
            key={`matte-${clip.id}`}
            ref={(el) => {
              if (el) {
                additionalMatteRefs.current.set(clip.id, el);
              } else {
                additionalMatteRefs.current.delete(clip.id);
              }
            }}
            src={streamUrl(clip.keyer.mattePath)}
            preload="auto"
            crossOrigin="anonymous"
            className="hidden"
            muted
            playsInline
            onSeeked={() => {
              if (!isPlaying) renderWebGL();
            }}
          />
        ) : null
      )}

      <div className="h-12 bg-[#171615] border-t border-white/10 flex items-center justify-between px-4 shrink-0 z-10">
        <div className="w-24 shrink-0" />

        <div className="flex items-center gap-3">
          <button
            onClick={handleStepBack}
            className="text-zinc-400 hover:text-white p-1.5 rounded-lg hover:bg-white/5 transition-colors cursor-pointer"
            title="Previous frame"
          >
            <SkipBack className="w-4 h-4" />
          </button>

          <button
            onClick={() => isPlaying ? onPause() : onPlay()}
            className="w-9 h-9 rounded-full flex items-center justify-center transition-all duration-200 border cursor-pointer bg-[#1d1b1a] hover:bg-[#e5a93c] text-[#f5f0ed] hover:text-[#151312] border-white/15 hover:border-[#e5a93c] shadow-md hover:shadow-[0_0_12px_rgba(229,169,60,0.4)]"
            title={isPlaying ? 'Pause' : 'Play'}
          >
            {isPlaying ? (
              <Pause className="w-4 h-4 fill-current" />
            ) : (
              <Play className="w-4 h-4 fill-current ml-0.5" />
            )}
          </button>

          <button
            onClick={handleStepForward}
            className="text-zinc-400 hover:text-white p-1.5 rounded-lg hover:bg-white/5 transition-colors cursor-pointer"
            title="Next frame"
          >
            <SkipForward className="w-4 h-4" />
          </button>

          <span className="text-zinc-400 text-xs font-mono tabular-nums ml-2 select-none">
            <span className="text-[#f5f0ed] font-medium">{formatTimecode(playheadPosition)}</span>
            <span className="text-zinc-600 mx-1">/</span>
            <span>{formatTimecode(videoDuration)}</span>
          </span>
        </div>

        <div className="flex items-center gap-2">
          <button
            onClick={toggleMulticamMode}
            className={`text-[10px] font-medium flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg border transition-all duration-150 cursor-pointer ${
              isMulticamMode
                ? 'bg-[#e5a93c]/15 border-[#e5a93c]/50 text-[#e5a93c]'
                : 'border-white/10 text-zinc-400 hover:text-white hover:border-white/20 hover:bg-white/5'
            }`}
            title="Toggle Multi-Cam Angle Grid"
          >
            <LayoutGrid className="w-3.5 h-3.5" />
            <span>Multi-Cam</span>
          </button>

          <button
            onClick={() => setShowScopes((prev) => !prev)}
            className={`text-[10px] font-medium flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg border transition-all duration-150 cursor-pointer ${
              showScopes
                ? 'bg-[#e5a93c]/15 border-[#e5a93c]/50 text-[#e5a93c]'
                : 'border-white/10 text-zinc-400 hover:text-white hover:border-white/20 hover:bg-white/5'
            }`}
            title="Toggle Color Scopes (Waveform / Vectorscope)"
          >
            <Activity className="w-3.5 h-3.5" />
            <span>Scopes</span>
          </button>

          <Dropdown
            value={previewZoom === 'fit' ? 'fit' : `${previewZoom}%`}
            onChange={(val) => setPreviewZoom(val === 'fit' ? 'fit' : parseInt(val as string))}
            options={[
              { value: 'fit', label: 'Fit' },
              { value: '25%', label: '25%' },
              { value: '50%', label: '50%' },
              { value: '75%', label: '75%' },
              { value: '100%', label: '100%' },
            ]}
            className="w-16"
          />

          <button
            onClick={() => containerRef.current?.requestFullscreen?.()}
            className="text-zinc-400 hover:text-white p-1.5 rounded-lg hover:bg-white/5 transition-all duration-150 cursor-pointer"
            title="Fullscreen"
          >
            <Maximize2 className="w-4 h-4" />
          </button>
        </div>
      </div>
    </div>
  );
};
