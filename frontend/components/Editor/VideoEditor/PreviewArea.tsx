/**
 * PreviewArea — Linear preview for the 3-lane editor.
 *
 * One magnetic spine clip under the playhead is rendered through WebGL
 * (with CorridorKey matte + optional backdrop), a seam transition may blend
 * in the next spine clip, text/sticker overlays are drawn on a 2D canvas
 * layered above, and spine + audio-lane media elements are driven through
 * the WebAudio mixer. Past the end of the spine the preview is black.
 */
import React, { useRef, useCallback, useState, useEffect, useLayoutEffect, useMemo } from 'react';
import type { SpineClip } from '@/types/nle';
import { DEFAULT_EFFECTS, DEFAULT_TRANSFORM, isDefaultEffects } from '@/types/nle';
import { WebGLVideoRenderer } from '@/lib/videoShaderMapper';
import { useAudioMixer } from '@/hooks/useAudioMixer';
import { VideoFrameDecoder } from '@/utils/videoFrameDecoder';
import { API_BASE, withMediaToken } from '@/constants';
import { formatTimecode } from './editorUtils';
import { Dropdown } from '@/components/ui/Dropdown';
import { useNLEStore } from '@/store/nleStore';
import {
  clipMediaPath,
  drawOverlayItem,
  getActiveAudioClips,
  getActiveOverlays,
  getActiveSpineClip,
  getTransitionAtPlayhead,
  mediaTimeForSpineClip,
  spineSourceTime,
  type ActiveTransition,
} from '@/lib/linearPreview';
import { SkipBack, SkipForward, Play, Pause, Maximize2 } from 'lucide-react';

const streamUrl = (p: string) =>
  withMediaToken(`${API_BASE}/api/v1/nle/stream?path=${encodeURIComponent(p)}`);

export interface PreviewAreaProps {
  compareMode: boolean;
  compareRatio: number;
  setCompareRatio: (v: number) => void;
  compareDragging: React.MutableRefObject<boolean>;
  onSeek: (time: number) => void;
  onPlay: () => void;
  onPause: () => void;
}

type TexSource = HTMLVideoElement | HTMLImageElement | VideoFrame | HTMLCanvasElement | null;

/**
 * PreviewArea - Renders preview area.
 */
export const PreviewArea: React.FC<PreviewAreaProps> = ({
  compareMode,
  compareRatio,
  setCompareRatio,
  compareDragging,
  onSeek,
  onPlay,
  onPause,
}) => {
  const spine = useNLEStore((s) => s.spine);
  const overlays = useNLEStore((s) => s.overlays);
  const audio = useNLEStore((s) => s.audio);
  const projectWidth = useNLEStore((s) => s.projectWidth);
  const projectHeight = useNLEStore((s) => s.projectHeight);
  const projectFps = useNLEStore((s) => s.projectFps);
  const playheadPosition = useNLEStore((s) => s.playheadPosition);
  const isPlaying = useNLEStore((s) => s.isPlaying);
  const duration = useNLEStore((s) => s.duration);

  const assignRef = <T,>(ref: React.RefObject<T | null>, el: T | null) => {
    (ref as { current: T | null }).current = el;
  };

  const videoRef = useRef<HTMLVideoElement>(null);
  const imageRef = useRef<HTMLImageElement>(null);
  const matteRef = useRef<HTMLVideoElement>(null);
  const backdropRef = useRef<HTMLImageElement>(null);
  const transVideoRef = useRef<HTMLVideoElement>(null);
  const transImageRef = useRef<HTMLImageElement>(null);
  const transMatteRef = useRef<HTMLVideoElement>(null);
  const transBackdropRef = useRef<HTMLImageElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const overlayCanvasRef = useRef<HTMLCanvasElement>(null);
  const rendererRef = useRef<WebGLVideoRenderer | null>(null);

  /** clipId -> live media element, read by useAudioMixer. */
  const mediaElementsRef = useRef<Map<string, HTMLMediaElement | null>>(new Map());
  const pendingSeekRef = useRef<Map<HTMLMediaElement, number>>(new Map());
  const solidCanvasCacheRef = useRef<Map<string, HTMLCanvasElement>>(new Map());

  const decodersRef = useRef<Map<string, { decoder: VideoFrameDecoder; url: string }>>(new Map());
  const [decodedFrame, setDecodedFrame] = useState<VideoFrame | null>(null);

  const activeClip = useMemo(
    () => getActiveSpineClip(spine, playheadPosition, projectFps),
    [spine, playheadPosition, projectFps],
  );
  const transition: ActiveTransition | null = useMemo(
    () => getTransitionAtPlayhead(spine, playheadPosition, projectFps),
    [spine, playheadPosition, projectFps],
  );
  const activeOverlays = useMemo(
    () => getActiveOverlays(overlays, playheadPosition, projectFps),
    [overlays, playheadPosition, projectFps],
  );

  const mainKeyer =
    activeClip?.keyer?.enabled && activeClip.mediaType === 'video' ? activeClip.keyer : undefined;
  const mainPath = activeClip ? clipMediaPath(activeClip) : '';
  const mainIsImage = activeClip?.mediaType === 'image';

  const nextClip = transition?.nextClip ?? null;
  const nextKeyer =
    nextClip?.keyer?.enabled && nextClip.mediaType === 'video' ? nextClip.keyer : undefined;
  const nextIsImage = nextClip?.mediaType === 'image';

  useAudioMixer(mediaElementsRef.current, spine, audio, isPlaying, playheadPosition, projectFps);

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

  const getDecoder = useCallback((clipId: string, url: string) => {
    const existing = decodersRef.current.get(clipId);
    if (existing && existing.url === url) return existing.decoder;
    existing?.decoder.destroy();
    const decoder = new VideoFrameDecoder(url);
    decodersRef.current.set(clipId, { decoder, url });
    return decoder;
  }, []);

  useEffect(() => {
    return () => {
      decodersRef.current.forEach(({ decoder }) => decoder.destroy());
      decodersRef.current.clear();
      setDecodedFrame((prev) => {
        prev?.close();
        return null;
      });
    };
  }, []);

  // Paused scrubbing decodes an exact VideoFrame for the active spine clip.
  useEffect(() => {
    if (isPlaying) {
      setDecodedFrame((prev) => {
        prev?.close();
        return null;
      });
      return;
    }
    if (!activeClip || activeClip.mediaType === 'image' || mainKeyer) {
      setDecodedFrame((prev) => {
        prev?.close();
        return null;
      });
      return;
    }
    const sourceTime = spineSourceTime(activeClip, playheadPosition, projectFps);
    const decoder = getDecoder(activeClip.id, streamUrl(clipMediaPath(activeClip)));
    let cancelled = false;
    decoder.getFrame(sourceTime).then((frame) => {
      if (cancelled) {
        frame?.close();
        return;
      }
      setDecodedFrame((prev) => {
        prev?.close();
        return frame;
      });
    });
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [
    isPlaying,
    playheadPosition,
    activeClip?.id,
    mainKeyer ? activeClip?.id : null,
    projectFps,
    getDecoder,
  ]);

  const solidCanvas = useCallback((color: string): HTMLCanvasElement => {
    const cache = solidCanvasCacheRef.current;
    let canvas = cache.get(color);
    if (!canvas) {
      canvas = document.createElement('canvas');
      canvas.width = 1;
      canvas.height = 1;
      const ctx = canvas.getContext('2d');
      if (ctx) {
        ctx.fillStyle = color;
        ctx.fillRect(0, 0, 1, 1);
      }
      cache.set(color, canvas);
    }
    return canvas;
  }, []);

  const drawOverlays = useCallback(() => {
    const canvas = overlayCanvasRef.current;
    if (!canvas) return;
    if (canvas.width !== projectWidth || canvas.height !== projectHeight) {
      canvas.width = projectWidth;
      canvas.height = projectHeight;
    }
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    ctx.clearRect(0, 0, projectWidth, projectHeight);
    for (const item of activeOverlays) {
      drawOverlayItem(ctx, item, projectWidth, projectHeight);
    }
  }, [activeOverlays, projectWidth, projectHeight]);

  const renderWebGL = useCallback(() => {
    drawOverlays();
    const renderer = rendererRef.current;
    const canvas = canvasRef.current;
    if (!renderer || !canvas) return;

    if (canvas.width !== projectWidth || canvas.height !== projectHeight) {
      canvas.width = projectWidth;
      canvas.height = projectHeight;
    }
    renderer.clear();
    if (!activeClip) return;

    const gl = canvas.getContext('webgl');

    const renderBackdrop = (
      clip: SpineClip,
      selfSource: TexSource,
      backdropImg: HTMLImageElement | null,
    ) => {
      const bg = clip.keyer?.background;
      if (!bg || bg.type === 'black') return;
      if (bg.type === 'color') {
        renderer.render(
          solidCanvas(bg.color || '#000000'),
          DEFAULT_EFFECTS,
          DEFAULT_TRANSFORM,
          projectWidth,
          projectHeight,
          undefined,
          false,
          null,
          'fill',
        );
      } else if (bg.type === 'image') {
        if (backdropImg) {
          renderer.render(
            backdropImg,
            DEFAULT_EFFECTS,
            DEFAULT_TRANSFORM,
            projectWidth,
            projectHeight,
            undefined,
            false,
            null,
            'fill',
          );
        }
      } else if (bg.type === 'blur') {
        // Preview approximation (export applies a gaussian blur): the
        // foreground plate itself, cover-filled behind the subject.
        if (selfSource) {
          renderer.render(
            selfSource,
            DEFAULT_EFFECTS,
            DEFAULT_TRANSFORM,
            projectWidth,
            projectHeight,
            undefined,
            false,
            null,
            'fill',
          );
        }
      }
    };

    const modTransform = (
      clip: SpineClip,
      opts: {
        opacityMult?: number;
        xOff?: number;
        yOff?: number;
        scaleMult?: number;
        opacity?: number;
      },
    ) => ({
      ...clip.transform,
      opacity: opts.opacity ?? clip.transform.opacity * (opts.opacityMult ?? 1),
      x: clip.transform.x + (opts.xOff ?? 0),
      y: clip.transform.y + (opts.yOff ?? 0),
      scaleX: clip.transform.scaleX * (opts.scaleMult ?? 1),
      scaleY: clip.transform.scaleY * (opts.scaleMult ?? 1),
    });

    const mainSource: TexSource = mainIsImage
      ? imageRef.current
      : decodedFrame && !mainKeyer
        ? decodedFrame
        : videoRef.current;
    const mainMatte = mainKeyer ? matteRef.current : null;
    const hasEffects = !isDefaultEffects(activeClip.effects);

    if (transition && nextClip) {
      const p = transition.progress;
      const t = transition.type;
      const transSource: TexSource = nextIsImage ? transImageRef.current : transVideoRef.current;
      const transMatte = nextKeyer ? transMatteRef.current : null;

      let outOpts: Parameters<typeof modTransform>[1] = {};
      let inOpts: Parameters<typeof modTransform>[1] = {};
      let wipe: 'left' | 'right' | null = null;

      switch (t) {
        case 'crossfade':
        case 'dissolve':
          outOpts = { opacityMult: 1 - p };
          inOpts = { opacityMult: p };
          break;
        case 'dip-to-black':
          outOpts = { opacity: p < 0.5 ? activeClip.transform.opacity * (1 - 2 * p) : 0 };
          inOpts = { opacity: p < 0.5 ? 0 : nextClip.transform.opacity * (2 * p - 1) };
          break;
        case 'dip-to-white':
          outOpts = { opacity: p < 0.5 ? activeClip.transform.opacity * (1 - 2 * p) : 0 };
          inOpts = { opacity: p < 0.5 ? 0 : nextClip.transform.opacity * (2 * p - 1) };
          break;
        case 'zoom-in':
          outOpts = { opacityMult: 1 - p, scaleMult: 1 + 0.4 * p };
          inOpts = { opacityMult: p, scaleMult: 0.7 + 0.3 * p };
          break;
        case 'slide-left':
          outOpts = { xOff: -p * projectWidth };
          inOpts = { xOff: (1 - p) * projectWidth };
          break;
        case 'slide-right':
          outOpts = { xOff: p * projectWidth };
          inOpts = { xOff: -(1 - p) * projectWidth };
          break;
        case 'wipe-left':
          wipe = 'left';
          break;
        case 'wipe-right':
          wipe = 'right';
          break;
      }

      if (mainKeyer) renderBackdrop(activeClip, mainSource, backdropRef.current);
      renderer.render(
        mainSource as never,
        activeClip.effects || DEFAULT_EFFECTS,
        modTransform(activeClip, outOpts),
        projectWidth,
        projectHeight,
        undefined,
        false,
        mainMatte,
        activeClip.fitMode,
      );

      if (t === 'dip-to-white') {
        const peak = 1 - Math.abs(2 * p - 1);
        if (peak > 0) {
          renderer.render(
            solidCanvas('#ffffff'),
            DEFAULT_EFFECTS,
            { ...DEFAULT_TRANSFORM, opacity: peak },
            projectWidth,
            projectHeight,
            undefined,
            false,
            null,
            'fill',
          );
        }
      }

      if (transSource) {
        if (nextKeyer) renderBackdrop(nextClip, transSource, transBackdropRef.current);
        if (wipe && gl) {
          gl.enable(gl.SCISSOR_TEST);
          if (wipe === 'left') {
            const x = Math.round((1 - p) * projectWidth);
            gl.scissor(x, 0, projectWidth - x, projectHeight);
          } else {
            gl.scissor(0, 0, Math.round(p * projectWidth), projectHeight);
          }
        }
        renderer.render(
          transSource as never,
          nextClip.effects || DEFAULT_EFFECTS,
          modTransform(nextClip, inOpts),
          projectWidth,
          projectHeight,
          undefined,
          false,
          transMatte,
          nextClip.fitMode,
        );
        if (wipe && gl) gl.disable(gl.SCISSOR_TEST);
      }
    } else if (compareMode && hasEffects && gl) {
      const splitX = Math.round(compareRatio * projectWidth);
      if (mainKeyer) renderBackdrop(activeClip, mainSource, backdropRef.current);
      gl.enable(gl.SCISSOR_TEST);
      gl.scissor(0, 0, splitX, projectHeight);
      renderer.render(
        mainSource as never,
        DEFAULT_EFFECTS,
        activeClip.transform,
        projectWidth,
        projectHeight,
        undefined,
        false,
        mainMatte,
        activeClip.fitMode,
      );
      gl.scissor(splitX, 0, projectWidth - splitX, projectHeight);
      renderer.render(
        mainSource as never,
        activeClip.effects || DEFAULT_EFFECTS,
        activeClip.transform,
        projectWidth,
        projectHeight,
        undefined,
        true,
        mainMatte,
        activeClip.fitMode,
      );
      gl.disable(gl.SCISSOR_TEST);
    } else {
      if (mainKeyer) renderBackdrop(activeClip, mainSource, backdropRef.current);
      renderer.render(
        mainSource as never,
        activeClip.effects || DEFAULT_EFFECTS,
        activeClip.transform,
        projectWidth,
        projectHeight,
        undefined,
        false,
        mainMatte,
        activeClip.fitMode,
      );
    }
  }, [
    activeClip,
    transition,
    nextClip,
    mainIsImage,
    mainKeyer,
    decodedFrame,
    nextIsImage,
    nextKeyer,
    compareMode,
    compareRatio,
    projectWidth,
    projectHeight,
    solidCanvas,
    drawOverlays,
  ]);

  const flushPendingSeek = useCallback(
    (el: HTMLMediaElement) => {
      const pending = pendingSeekRef.current.get(el);
      if (pending !== undefined) {
        pendingSeekRef.current.delete(el);
        el.currentTime = pending;
      }
      if (!isPlaying) renderWebGL();
    },
    [isPlaying, renderWebGL],
  );

  const syncMedia = useCallback((el: HTMLMediaElement | null, mediaTime: number) => {
    if (!el || !Number.isFinite(mediaTime)) return;
    if (Math.abs(el.currentTime - mediaTime) > 0.05) {
      if (el.seeking) pendingSeekRef.current.set(el, mediaTime);
      else el.currentTime = mediaTime;
    }
  }, []);

  // Position all live media elements at the playhead.
  useEffect(() => {
    if (activeClip && activeClip.mediaType === 'video') {
      const mediaTime = mediaTimeForSpineClip(activeClip, playheadPosition, projectFps);
      syncMedia(videoRef.current, mediaTime);
      if (mainKeyer) syncMedia(matteRef.current, mediaTime);
    }
    if (transition && nextClip && nextClip.mediaType === 'video') {
      // Incoming frames start at its inPoint when the transition window opens.
      const windowStart = nextClip.startFrame / projectFps - transition.durationSec;
      const rel = Math.max(0, playheadPosition - windowStart);
      const speed = nextClip.speed === 0 ? 0 : nextClip.speed;
      const sourceTime = nextClip.inPoint + rel * speed;
      const mediaTime = nextKeyer ? Math.max(0, sourceTime - nextClip.inPoint) : sourceTime;
      syncMedia(transVideoRef.current, mediaTime);
      if (nextKeyer) syncMedia(transMatteRef.current, mediaTime);
    }
    for (const clip of audio) {
      const el = mediaElementsRef.current.get(clip.id);
      if (!el) continue;
      const startSec = clip.startFrame / projectFps;
      const endSec = startSec + clip.durationFrames / projectFps;
      if (playheadPosition >= startSec && playheadPosition < endSec) {
        syncMedia(el, clip.inPoint + Math.max(0, playheadPosition - startSec));
      }
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [playheadPosition, projectFps, syncMedia]);

  // Play/pause all live elements together with the transport.
  useEffect(() => {
    const playEl = (el: HTMLMediaElement | null) => {
      el?.play().catch(() => {});
    };
    const pauseEl = (el: HTMLMediaElement | null) => {
      el?.pause();
    };

    if (isPlaying) {
      if (activeClip && activeClip.mediaType === 'video' && activeClip.speed !== 0) {
        playEl(videoRef.current);
        if (mainKeyer) playEl(matteRef.current);
      }
      if (transition && nextClip && nextClip.mediaType === 'video') {
        playEl(transVideoRef.current);
        if (nextKeyer) playEl(transMatteRef.current);
      }
      for (const clip of getActiveAudioClips(audio, playheadPosition, projectFps)) {
        playEl(mediaElementsRef.current.get(clip.id) ?? null);
      }
    } else {
      pauseEl(videoRef.current);
      pauseEl(matteRef.current);
      pauseEl(transVideoRef.current);
      pauseEl(transMatteRef.current);
      for (const clip of audio) {
        pauseEl(mediaElementsRef.current.get(clip.id) ?? null);
      }
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isPlaying, activeClip?.id, transition?.nextClip.id]);

  useEffect(() => {
    let frameId = 0;
    const loop = () => {
      renderWebGL();
      if (isPlaying) frameId = requestAnimationFrame(loop);
    };
    if (isPlaying) {
      frameId = requestAnimationFrame(loop);
    } else {
      renderWebGL();
    }
    return () => cancelAnimationFrame(frameId);
  }, [isPlaying, renderWebGL]);

  useEffect(() => {
    if (!isPlaying) renderWebGL();
  }, [playheadPosition, renderWebGL, isPlaying]);

  // Master playhead clock during playback.
  useEffect(() => {
    if (!isPlaying) return;
    let frameId = 0;
    let lastTime = performance.now();
    const tick = (now: number) => {
      const dt = (now - lastTime) / 1000;
      lastTime = now;
      if (dt > 0) {
        const state = useNLEStore.getState();
        const nextPos = state.playheadPosition + dt;
        if (state.duration > 0 && nextPos >= state.duration) {
          onSeek(state.duration);
          onPause();
          return;
        }
        onSeek(nextPos);
      }
      frameId = requestAnimationFrame(tick);
    };
    frameId = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frameId);
  }, [isPlaying, onSeek, onPause]);

  const containerRef = useRef<HTMLDivElement>(null);
  const [previewZoom, setPreviewZoom] = useState<'fit' | number>('fit');
  const [canvasDisplaySize, setCanvasDisplaySize] = useState<{
    width: number;
    height: number;
  } | null>(null);
  const compareHandleRef = useRef<HTMLDivElement>(null);
  void compareHandleRef;

  useLayoutEffect(() => {
    const container = containerRef.current;
    if (!container) return;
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

  const handleCompareMouseDown = useCallback(
    (e: React.MouseEvent) => {
      e.preventDefault();
      compareDragging.current = true;
      const onMove = (ev: MouseEvent) => {
        if (!compareDragging.current || !containerRef.current) return;
        const rect = containerRef.current.getBoundingClientRect();
        const x = (ev.clientX - rect.left) / rect.width;
        setCompareRatio(Math.max(0.05, Math.min(0.95, x)));
      };
      const onUp = () => {
        compareDragging.current = false;
        window.removeEventListener('mousemove', onMove);
        window.removeEventListener('mouseup', onUp);
      };
      window.addEventListener('mousemove', onMove);
      window.addEventListener('mouseup', onUp);
    },
    [compareDragging, setCompareRatio],
  );

  const handleStepBack = useCallback(() => {
    onSeek(Math.max(0, playheadPosition - 1 / projectFps));
  }, [playheadPosition, onSeek, projectFps]);

  const handleStepForward = useCallback(() => {
    onSeek(playheadPosition + 1 / projectFps);
  }, [playheadPosition, onSeek, projectFps]);

  const hasEffects = activeClip ? !isDefaultEffects(activeClip.effects) : false;
  const registerMedia = (id: string) => (el: HTMLMediaElement | null) => {
    if (el) mediaElementsRef.current.set(id, el);
    else mediaElementsRef.current.delete(id);
  };

  const backdropFor = (clip: SpineClip | null) =>
    clip?.keyer?.background?.type === 'image' ? clip.keyer.background.imagePath : undefined;

  return (
    <div className="relative w-full h-full flex flex-col bg-[#151312]">
      <div
        ref={containerRef}
        className="flex-1 w-full min-h-0 relative flex items-center justify-center overflow-hidden"
      >
        <div
          className="relative shrink-0"
          style={{
            width: canvasDisplaySize ? canvasDisplaySize.width : '100%',
            height: canvasDisplaySize ? canvasDisplaySize.height : '100%',
            transform: previewZoom === 'fit' ? undefined : `scale(${previewZoom / 100})`,
          }}
        >
          <canvas
            ref={canvasRef}
            data-nle-preview-canvas="true"
            className="block w-full h-full bg-black shadow-2xl"
          />
          <canvas
            ref={overlayCanvasRef}
            data-nle-overlay-canvas="true"
            className="absolute inset-0 w-full h-full pointer-events-none"
          />
        </div>

        {compareMode && hasEffects && (
          <div
            className="absolute top-0 bottom-0 w-0.5 bg-[#e5a93c] cursor-ew-resize z-10 shadow-[0_0_8px_rgba(229,169,60,0.6)]"
            style={{ left: `${compareRatio * 100}%` }}
            onMouseDown={handleCompareMouseDown}
          >
            <div className="absolute top-1/2 -translate-y-1/2 -translate-x-1/2 w-6 h-6 bg-[#e5a93c] text-[#151312] rounded-full flex items-center justify-center shadow-lg font-bold">
              <svg className="w-3 h-3" fill="none" stroke="currentColor" viewBox="0 0 24 24">
                <path
                  strokeLinecap="round"
                  strokeLinejoin="round"
                  strokeWidth={2.5}
                  d="M8 9l4-4 4 4m0 6l-4 4-4-4"
                />
              </svg>
            </div>
          </div>
        )}

        {compareMode && hasEffects && (
          <>
            <span className="absolute top-2 left-2 text-[10px] text-white/70 bg-black/50 rounded px-1.5 py-0.5 z-10">
              Before
            </span>
            <span className="absolute top-2 right-2 text-[10px] text-white/70 bg-black/50 rounded px-1.5 py-0.5 z-10">
              After
            </span>
          </>
        )}
      </div>

      {/* Main spine media */}
      {activeClip && mainIsImage && (
        <img
          key={activeClip.id}
          ref={imageRef}
          src={streamUrl(mainPath)}
          crossOrigin="anonymous"
          className="hidden"
          onLoad={() => renderWebGL()}
          onError={(e) => console.error('[PreviewArea:img] Error loading image:', mainPath, e)}
        />
      )}
      {activeClip && !mainIsImage && (
        <video
          key={`${activeClip.id}:${mainPath}`}
          ref={(el) => {
            assignRef(videoRef, el);
            registerMedia(activeClip.id)(el);
          }}
          src={streamUrl(mainPath)}
          preload="auto"
          crossOrigin="anonymous"
          playsInline
          className="hidden"
          onSeeked={(e) => flushPendingSeek(e.currentTarget)}
          onLoadedData={() => {
            if (!isPlaying) renderWebGL();
          }}
          onError={(e) => console.error('[PreviewArea:video] Error loading video:', mainPath, e)}
        />
      )}
      {mainKeyer && (
        <video
          key={`matte:${mainKeyer.mattePath}`}
          ref={matteRef}
          src={streamUrl(mainKeyer.mattePath)}
          preload="auto"
          crossOrigin="anonymous"
          playsInline
          muted
          className="hidden"
          onSeeked={(e) => flushPendingSeek(e.currentTarget)}
          onLoadedData={() => {
            if (!isPlaying) renderWebGL();
          }}
        />
      )}
      {backdropFor(activeClip) && (
        <img
          key={`bg:${backdropFor(activeClip)}`}
          ref={backdropRef}
          src={streamUrl(backdropFor(activeClip) as string)}
          crossOrigin="anonymous"
          className="hidden"
          onLoad={() => renderWebGL()}
        />
      )}

      {/* Incoming transition media */}
      {nextClip && nextIsImage && (
        <img
          key={nextClip.id}
          ref={transImageRef}
          src={streamUrl(clipMediaPath(nextClip))}
          crossOrigin="anonymous"
          className="hidden"
          onLoad={() => renderWebGL()}
        />
      )}
      {nextClip && !nextIsImage && (
        <video
          key={`trans:${nextClip.id}:${clipMediaPath(nextClip)}`}
          ref={(el) => {
            assignRef(transVideoRef, el);
            registerMedia(nextClip.id)(el);
          }}
          src={streamUrl(clipMediaPath(nextClip))}
          preload="auto"
          crossOrigin="anonymous"
          playsInline
          className="hidden"
          onSeeked={(e) => flushPendingSeek(e.currentTarget)}
          onLoadedData={() => {
            if (!isPlaying) renderWebGL();
          }}
        />
      )}
      {nextKeyer && (
        <video
          key={`trans-matte:${nextKeyer.mattePath}`}
          ref={transMatteRef}
          src={streamUrl(nextKeyer.mattePath)}
          preload="auto"
          crossOrigin="anonymous"
          playsInline
          muted
          className="hidden"
          onSeeked={(e) => flushPendingSeek(e.currentTarget)}
        />
      )}
      {backdropFor(nextClip) && (
        <img
          key={`trans-bg:${backdropFor(nextClip)}`}
          ref={transBackdropRef}
          src={streamUrl(backdropFor(nextClip) as string)}
          crossOrigin="anonymous"
          className="hidden"
          onLoad={() => renderWebGL()}
        />
      )}

      {/* Audio lane */}
      {audio.map((clip) => (
        <audio
          key={clip.id}
          ref={registerMedia(clip.id)}
          src={streamUrl(clip.proxyPath || clip.sourcePath)}
          preload="auto"
          playsInline
          className="hidden"
          onSeeked={(e) => flushPendingSeek(e.currentTarget)}
        />
      ))}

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
            onClick={() => (isPlaying ? onPause() : onPlay())}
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
            <span className="text-[#f5f0ed] font-medium">
              {formatTimecode(playheadPosition, projectFps)}
            </span>
            <span className="text-zinc-600 mx-1">/</span>
            <span>{formatTimecode(duration, projectFps)}</span>
          </span>
        </div>

        <div className="flex items-center gap-2">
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
