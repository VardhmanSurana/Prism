import React, { useState, useEffect, useRef, useCallback } from 'react';
import {
  Play,
  Pause,
  SkipBack,
  SkipForward,
  Volume2,
  Volume1,
  VolumeX,
  Maximize2,
  Minimize2,
  ZoomIn,
  ZoomOut,
  RotateCw,
  Repeat,
  Sparkles,
  Loader2,
} from 'lucide-react';
import { API_BASE, withMediaToken } from '@/constants';

interface QuickLookInfo {
  path: string;
  filename: string;
  file_size: number;
  mime_type: string;
  is_video: boolean;
  width?: number;
  height?: number;
  duration_secs?: number;
  fps?: number;
  siblings: string[];
  current_index: number;
  photo_id?: number;
}

/**
 * QuickLookView — Ultra-Fast, Minimal Media Viewer
 * Contains ONLY:
 * 1. Centered Media (Image / Video)
 * 2. General Player Control Bar at the bottom
 * 3. "Open in Prism" button to transition into the full app
 */
export const QuickLookView: React.FC = () => {
  const [currentPath, setCurrentPath] = useState<string>(() => {
    const params = new URLSearchParams(window.location.search);
    return params.get('path') || params.get('file') || '';
  });

  const [mediaInfo, setMediaInfo] = useState<QuickLookInfo | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  // Viewport interactions (image zoom/pan/rotation)
  const [zoom, setZoom] = useState(1.0);
  const [pan, setPan] = useState({ x: 0, y: 0 });
  const [rotation, setRotation] = useState(0);
  const [isDragging, setIsDragging] = useState(false);
  const [dragStart, setDragStart] = useState({ x: 0, y: 0 });

  // UI state
  const [showControls, setShowControls] = useState(true);
  const [isOpeningInPrism, setIsOpeningInPrism] = useState(false);
  const [isFullscreen, setIsFullscreen] = useState(false);

  // Video playback state
  const videoRef = useRef<HTMLVideoElement | null>(null);
  const [isPlaying, setIsPlaying] = useState(false);
  const [currentTime, setCurrentTime] = useState(0);
  const [duration, setDuration] = useState(0);
  const [volume, setVolume] = useState(1.0);
  const [isMuted, setIsMuted] = useState(false);
  const [isLooping, setIsLooping] = useState(true);
  const [isSeeking, setIsSeeking] = useState(false);
  const [showVolumeSlider, setShowVolumeSlider] = useState(false);

  const controlsTimeoutRef = useRef<NodeJS.Timeout | null>(null);

  // Reliable Autoplay with policy fallback
  const attemptPlay = useCallback(async () => {
    const el = videoRef.current;
    if (!el) return;
    try {
      await el.play();
      setIsPlaying(true);
    } catch (err: any) {
      // If browser blocks unmuted autoplay without prior gesture, start muted
      if (err.name === 'NotAllowedError') {
        try {
          el.muted = true;
          setIsMuted(true);
          await el.play();
          setIsPlaying(true);
        } catch (fallbackErr) {
          setIsPlaying(false);
        }
      } else {
        setIsPlaying(false);
      }
    }
  }, []);

  // Auto-hide controls during inactivity (General player UX)
  const resetControlsTimeout = useCallback(() => {
    setShowControls(true);
    if (controlsTimeoutRef.current) {
      clearTimeout(controlsTimeoutRef.current);
    }
    controlsTimeoutRef.current = setTimeout(() => {
      // Keep controls visible if video is paused
      if (videoRef.current && videoRef.current.paused) return;
      setShowControls(false);
    }, 2200);
  }, []);

  useEffect(() => {
    const handleMouseMove = () => resetControlsTimeout();
    window.addEventListener('mousemove', handleMouseMove);
    resetControlsTimeout();
    return () => {
      window.removeEventListener('mousemove', handleMouseMove);
      if (controlsTimeoutRef.current) clearTimeout(controlsTimeoutRef.current);
    };
  }, [resetControlsTimeout]);

  // Load media info
  useEffect(() => {
    if (!currentPath) {
      setLoading(false);
      setError('No media path provided');
      return;
    }

    let isMounted = true;
    setLoading(true);
    setError(null);
    setZoom(1.0);
    setPan({ x: 0, y: 0 });
    setRotation(0);
    setCurrentTime(0);

    fetch(`${API_BASE}/api/v1/quicklook/info?path=${encodeURIComponent(currentPath)}`)
      .then(async (res) => {
        if (!res.ok) {
          const errText = await res.text();
          throw new Error(errText || `Failed to read media (${res.status})`);
        }
        return res.json();
      })
      .then((data: QuickLookInfo) => {
        if (isMounted) {
          setMediaInfo(data);
          document.title = `${data.filename} — Quick Look`;
          setLoading(false);
        }
      })
      .catch((err) => {
        if (isMounted) {
          setError(err.message);
          setLoading(false);
        }
      });

    return () => {
      isMounted = false;
    };
  }, [currentPath]);

  const streamUrl = currentPath
    ? withMediaToken(`${API_BASE}/api/v1/quicklook/stream?path=${encodeURIComponent(currentPath)}`)
    : '';

  // Trigger autoplay whenever video stream changes
  useEffect(() => {
    if (mediaInfo?.is_video && streamUrl) {
      // Small tick to ensure DOM element is ready
      const timer = setTimeout(() => {
        attemptPlay();
      }, 50);
      return () => clearTimeout(timer);
    }
  }, [mediaInfo?.is_video, streamUrl, attemptPlay]);

  // Navigation across sibling files
  const handlePrev = useCallback(() => {
    if (!mediaInfo || mediaInfo.siblings.length <= 1) return;
    const prevIdx = (mediaInfo.current_index - 1 + mediaInfo.siblings.length) % mediaInfo.siblings.length;
    setCurrentPath(mediaInfo.siblings[prevIdx]);
  }, [mediaInfo]);

  const handleNext = useCallback(() => {
    if (!mediaInfo || mediaInfo.siblings.length <= 1) return;
    const nextIdx = (mediaInfo.current_index + 1) % mediaInfo.siblings.length;
    setCurrentPath(mediaInfo.siblings[nextIdx]);
  }, [mediaInfo]);

  // Open in Prism Studio hand-off
  const handleOpenInPrism = useCallback(async () => {
    if (!currentPath || isOpeningInPrism) return;
    setIsOpeningInPrism(true);

    try {
      const res = await fetch(`${API_BASE}/api/v1/quicklook/open-in-prism`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ path: currentPath }),
      });

      if (!res.ok) {
        throw new Error('Could not open in Prism');
      }

      const data = await res.json();
      if (data.url) {
        window.location.href = data.url;
      } else {
        window.location.href = `/?photo=${data.photo_id}`;
      }
    } catch (err: any) {
      alert(`Could not open in Prism: ${err.message}`);
      setIsOpeningInPrism(false);
    }
  }, [currentPath, isOpeningInPrism]);

  // Fullscreen toggle
  const toggleFullscreen = useCallback(() => {
    if (!document.fullscreenElement) {
      document.documentElement.requestFullscreen().then(() => setIsFullscreen(true)).catch(() => {});
    } else {
      document.exitFullscreen().then(() => setIsFullscreen(false)).catch(() => {});
    }
  }, []);

  // Keyboard navigation
  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) return;

      switch (e.key) {
        case 'ArrowLeft':
        case 'h':
          e.preventDefault();
          handlePrev();
          break;
        case 'ArrowRight':
        case 'l':
          e.preventDefault();
          handleNext();
          break;
        case ' ': // Space: toggle play/pause or zoom
          e.preventDefault();
          if (mediaInfo?.is_video && videoRef.current) {
            if (videoRef.current.paused) {
              videoRef.current.play();
              setIsPlaying(true);
            } else {
              videoRef.current.pause();
              setIsPlaying(false);
            }
          } else {
            setZoom((z) => (z > 1.05 ? 1.0 : 2.0));
            setPan({ x: 0, y: 0 });
          }
          break;
        case 'Enter':
        case 'o':
        case 'O':
          e.preventDefault();
          handleOpenInPrism();
          break;
        case 'r':
        case 'R':
          e.preventDefault();
          setRotation((r) => (r + 90) % 360);
          break;
        case 'f':
        case 'F':
          e.preventDefault();
          toggleFullscreen();
          break;
        case 'm':
        case 'M':
          e.preventDefault();
          setIsMuted((m) => {
            const next = !m;
            if (videoRef.current) videoRef.current.muted = next;
            return next;
          });
          break;
        case 'ArrowUp':
          if (mediaInfo?.is_video && videoRef.current) {
            e.preventDefault();
            const newVol = Math.min(1.0, volume + 0.1);
            setVolume(newVol);
            videoRef.current.volume = newVol;
            if (isMuted) {
              setIsMuted(false);
              videoRef.current.muted = false;
            }
          }
          break;
        case 'ArrowDown':
          if (mediaInfo?.is_video && videoRef.current) {
            e.preventDefault();
            const newVol = Math.max(0, volume - 0.1);
            setVolume(newVol);
            videoRef.current.volume = newVol;
          }
          break;
        case 'Escape':
          e.preventDefault();
          if (document.fullscreenElement) {
            document.exitFullscreen();
          } else {
            window.close();
          }
          break;
      }
    };

    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [handlePrev, handleNext, handleOpenInPrism, mediaInfo, toggleFullscreen, volume, isMuted]);

  // Mouse wheel zoom for images
  const handleWheel = (e: React.WheelEvent) => {
    if (mediaInfo?.is_video) return;
    e.preventDefault();
    const zoomFactor = e.deltaY < 0 ? 1.15 : 0.85;
    setZoom((z) => Math.max(0.5, Math.min(10.0, z * zoomFactor)));
  };

  // Drag to pan zoomed image
  const handleMouseDown = (e: React.MouseEvent) => {
    if (zoom <= 1.05) return;
    setIsDragging(true);
    setDragStart({ x: e.clientX - pan.x, y: e.clientY - pan.y });
  };

  const handleMouseMove = (e: React.MouseEvent) => {
    if (!isDragging) return;
    setPan({
      x: e.clientX - dragStart.x,
      y: e.clientY - dragStart.y,
    });
  };

  const handleMouseUp = () => {
    setIsDragging(false);
  };

  const formatTime = (seconds: number) => {
    if (isNaN(seconds) || seconds < 0) return '00:00';
    const m = Math.floor(seconds / 60);
    const s = Math.floor(seconds % 60);
    return `${m.toString().padStart(2, '0')}:${s.toString().padStart(2, '0')}`;
  };

  const progressPercent = duration > 0 ? (currentTime / duration) * 100 : 0;

  return (
    <div
      className="relative w-screen h-screen bg-[#0c0a09] select-none overflow-hidden flex items-center justify-center font-sans"
      onWheel={handleWheel}
      onMouseDown={handleMouseDown}
      onMouseMove={handleMouseMove}
      onMouseUp={handleMouseUp}
    >
      {/* ── ATMOSPHERIC GLOW ORBS (Subtle ambient depth from DESIGN.md) ────── */}
      <div
        className="absolute top-1/4 left-1/4 w-[500px] h-[500px] rounded-full bg-[#c084fc] blur-[160px] opacity-[0.05] pointer-events-none"
        aria-hidden="true"
      />
      <div
        className="absolute bottom-1/4 right-1/4 w-[560px] h-[560px] rounded-full bg-[#fdba74] blur-[170px] opacity-[0.06] pointer-events-none"
        aria-hidden="true"
      />

      {/* ── MAIN MEDIA DISPLAY (Unobstructed full bleed) ───────────────────── */}
      <div className="relative w-full h-full flex items-center justify-center">
        {loading ? (
          <div className="flex flex-col items-center gap-2 text-[#a8a29e]">
            <Loader2 className="w-6 h-6 animate-spin text-[#fdba74]" />
          </div>
        ) : error ? (
          <div className="max-w-md p-6 bg-[#1c1917] border border-[#292524] rounded-2xl text-center shadow-2xl">
            <p className="font-serif text-base text-[#ffb4ab] mb-2">Could Not Preview Media</p>
            <p className="text-xs text-[#a8a29e] font-mono mb-4 break-all">{error}</p>
            <button
              onClick={() => window.location.reload()}
              className="px-4 py-1.5 rounded-full border border-[#332e2b] text-xs text-[#f5f5f4] hover:bg-[#24201d] transition-colors"
            >
              Retry
            </button>
          </div>
        ) : mediaInfo?.is_video ? (
          <div className="relative w-full h-full flex items-center justify-center">
            <video
              ref={videoRef}
              key={streamUrl}
              src={streamUrl}
              autoPlay
              loop={isLooping}
              playsInline
              muted={isMuted}
              onCanPlay={() => {
                attemptPlay();
              }}
              onLoadedData={() => {
                attemptPlay();
              }}
              onTimeUpdate={() => {
                if (videoRef.current && !isSeeking) {
                  setCurrentTime(videoRef.current.currentTime);
                  setDuration(videoRef.current.duration || 0);
                }
              }}
              onLoadedMetadata={() => {
                if (videoRef.current) {
                  setDuration(videoRef.current.duration || 0);
                  videoRef.current.volume = volume;
                }
                attemptPlay();
              }}
              onPlay={() => setIsPlaying(true)}
              onPause={() => setIsPlaying(false)}
              onClick={() => {
                if (!videoRef.current) return;
                if (videoRef.current.paused) {
                  videoRef.current.play().catch(() => {});
                } else {
                  videoRef.current.pause();
                }
              }}
              className="max-h-full max-w-full object-contain cursor-pointer"
            />
          </div>
        ) : (
          <img
            src={streamUrl}
            alt={mediaInfo?.filename || 'Quick Look'}
            draggable={false}
            onDoubleClick={() => {
              setZoom((z) => (z > 1.05 ? 1.0 : 2.0));
              setPan({ x: 0, y: 0 });
            }}
            style={{
              transform: `translate(${pan.x}px, ${pan.y}px) scale(${zoom}) rotate(${rotation}deg)`,
              cursor: zoom > 1.05 ? (isDragging ? 'grabbing' : 'grab') : 'default',
            }}
            className="max-h-full max-w-full object-contain transition-transform duration-75 origin-center"
          />
        )}
      </div>

      {/* ── GENERAL PLAYER & OPEN IN PRISM (BOTTOM CONTROL DOCK) ──────────── */}
      {mediaInfo && (
        <div
          className={`fixed bottom-6 left-1/2 -translate-x-1/2 z-50 transition-all duration-300 pointer-events-auto ${
            showControls ? 'opacity-100 translate-y-0' : 'opacity-0 translate-y-2 pointer-events-none'
          }`}
        >
          {mediaInfo.is_video ? (
            /* ── STANDARD VIDEO PLAYER ── */
            <div className="w-[92vw] max-w-2xl bg-[#1c1917]/90 backdrop-blur-2xl border border-[#292524] rounded-2xl shadow-[0_20px_50px_-10px_rgba(0,0,0,0.85)] p-3 space-y-2.5">
              {/* Timeline Scrubber Bar */}
              <div className="relative group w-full flex items-center h-4 cursor-pointer">
                <input
                  type="range"
                  min={0}
                  max={duration || 100}
                  step={0.1}
                  value={currentTime}
                  onMouseDown={() => setIsSeeking(true)}
                  onChange={(e) => {
                    const val = parseFloat(e.target.value);
                    setCurrentTime(val);
                    if (videoRef.current) videoRef.current.currentTime = val;
                  }}
                  onMouseUp={() => setIsSeeking(false)}
                  className="absolute inset-0 w-full h-full opacity-0 cursor-pointer z-10"
                />
                {/* Track background */}
                <div className="w-full h-1.5 group-hover:h-2 bg-[#292524] rounded-full overflow-hidden transition-all duration-150">
                  <div
                    className="h-full bg-gradient-to-r from-[#fdba74] to-[#f5f5f4] rounded-full"
                    style={{ width: `${progressPercent}%` }}
                  />
                </div>
              </div>

              {/* Controls Row */}
              <div className="flex items-center justify-between gap-3 text-[#a8a29e]">
                {/* Left Controls: Play/Pause, Prev, Next, Time */}
                <div className="flex items-center gap-1.5">
                  {/* Play / Pause */}
                  <button
                    onClick={() => {
                      if (!videoRef.current) return;
                      if (videoRef.current.paused) {
                        attemptPlay();
                      } else {
                        videoRef.current.pause();
                      }
                    }}
                    title={isPlaying ? 'Pause (Space)' : 'Play (Space)'}
                    className="p-2 rounded-full hover:bg-[#24201d] text-[#f5f5f4] hover:text-white transition-colors"
                  >
                    {isPlaying ? <Pause className="w-4 h-4 fill-current" /> : <Play className="w-4 h-4 fill-current ml-0.5" />}
                  </button>

                  {/* Previous Media */}
                  <button
                    onClick={handlePrev}
                    disabled={mediaInfo.siblings.length <= 1}
                    title="Previous Media (←)"
                    className="p-1.5 rounded-full hover:bg-[#24201d] hover:text-[#f5f5f4] disabled:opacity-30 disabled:hover:bg-transparent transition-colors"
                  >
                    <SkipBack className="w-4 h-4" />
                  </button>

                  {/* Next Media */}
                  <button
                    onClick={handleNext}
                    disabled={mediaInfo.siblings.length <= 1}
                    title="Next Media (→)"
                    className="p-1.5 rounded-full hover:bg-[#24201d] hover:text-[#f5f5f4] disabled:opacity-30 disabled:hover:bg-transparent transition-colors"
                  >
                    <SkipForward className="w-4 h-4" />
                  </button>

                  {/* Time Counter */}
                  <div className="ml-2 font-mono text-[11px] text-[#a8a29e] tracking-tight">
                    <span className="text-[#f5f5f4] font-medium">{formatTime(currentTime)}</span>
                    <span className="text-[#78716c] mx-1">/</span>
                    <span className="text-[#78716c]">{formatTime(duration)}</span>
                  </div>
                </div>

                {/* Right Controls: Volume, Loop, Fullscreen, and OPEN IN PRISM */}
                <div className="flex items-center gap-2">
                  {/* Volume Group */}
                  <div
                    className="relative flex items-center"
                    onMouseEnter={() => setShowVolumeSlider(true)}
                    onMouseLeave={() => setShowVolumeSlider(false)}
                  >
                    <button
                      onClick={() => {
                        setIsMuted((m) => {
                          const next = !m;
                          if (videoRef.current) videoRef.current.muted = next;
                          return next;
                        });
                      }}
                      title="Mute / Unmute (M)"
                      className="p-1.5 rounded-full hover:bg-[#24201d] hover:text-[#f5f5f4] transition-colors"
                    >
                      {isMuted || volume === 0 ? (
                        <VolumeX className="w-4 h-4 text-[#ffb4ab]" />
                      ) : volume < 0.5 ? (
                        <Volume1 className="w-4 h-4" />
                      ) : (
                        <Volume2 className="w-4 h-4" />
                      )}
                    </button>

                    {showVolumeSlider && (
                      <div className="absolute bottom-full mb-2 left-1/2 -translate-x-1/2 bg-[#1c1917] border border-[#292524] p-2 rounded-full shadow-lg flex items-center">
                        <input
                          type="range"
                          min={0}
                          max={1}
                          step={0.05}
                          value={isMuted ? 0 : volume}
                          onChange={(e) => {
                            const val = parseFloat(e.target.value);
                            setVolume(val);
                            if (videoRef.current) {
                              videoRef.current.volume = val;
                              if (val > 0 && isMuted) {
                                setIsMuted(false);
                                videoRef.current.muted = false;
                              }
                            }
                          }}
                          className="w-18 h-1 bg-[#292524] rounded-full appearance-none cursor-pointer accent-[#fdba74]"
                        />
                      </div>
                    )}
                  </div>

                  {/* Loop toggle */}
                  <button
                    onClick={() => setIsLooping((l) => !l)}
                    title={isLooping ? 'Loop: On' : 'Loop: Off'}
                    className={`p-1.5 rounded-full hover:bg-[#24201d] transition-colors ${
                      isLooping ? 'text-[#fdba74]' : 'text-[#78716c] hover:text-[#f5f5f4]'
                    }`}
                  >
                    <Repeat className="w-4 h-4" />
                  </button>

                  {/* Fullscreen */}
                  <button
                    onClick={toggleFullscreen}
                    title="Fullscreen (F)"
                    className="p-1.5 rounded-full hover:bg-[#24201d] hover:text-[#f5f5f4] transition-colors"
                  >
                    {isFullscreen ? <Minimize2 className="w-4 h-4" /> : <Maximize2 className="w-4 h-4" />}
                  </button>

                  {/* Hairline Divider */}
                  <div className="w-[1px] h-4 bg-[#292524] mx-1" />

                  {/* OPEN IN PRISM BUTTON */}
                  <button
                    onClick={handleOpenInPrism}
                    disabled={isOpeningInPrism}
                    title="Open in Prism App (Enter / O)"
                    className="flex items-center gap-1.5 px-3.5 py-1.5 rounded-full bg-[#f5f5f4] hover:bg-white text-[#0c0a09] font-medium text-xs tracking-tight shadow-[0_0_15px_rgba(245,245,244,0.15)] active:scale-95 transition-all"
                  >
                    <Sparkles className="w-3.5 h-3.5 fill-current text-[#0c0a09]" />
                    <span className="font-semibold">{isOpeningInPrism ? 'Opening...' : 'Open in Prism'}</span>
                  </button>
                </div>
              </div>
            </div>
          ) : (
            /* ── STANDARD PHOTO PLAYER / VIEWER DOCK ── */
            <div className="bg-[#1c1917]/90 backdrop-blur-2xl border border-[#292524] rounded-full shadow-[0_20px_50px_-10px_rgba(0,0,0,0.85)] px-4 py-2 flex items-center gap-3 text-[#a8a29e]">
              {/* Previous Photo */}
              <button
                onClick={handlePrev}
                disabled={mediaInfo.siblings.length <= 1}
                title="Previous Photo (←)"
                className="p-1.5 rounded-full hover:bg-[#24201d] hover:text-[#f5f5f4] disabled:opacity-30 disabled:hover:bg-transparent transition-colors"
              >
                <SkipBack className="w-4 h-4" />
              </button>

              {/* Next Photo */}
              <button
                onClick={handleNext}
                disabled={mediaInfo.siblings.length <= 1}
                title="Next Photo (→)"
                className="p-1.5 rounded-full hover:bg-[#24201d] hover:text-[#f5f5f4] disabled:opacity-30 disabled:hover:bg-transparent transition-colors"
              >
                <SkipForward className="w-4 h-4" />
              </button>

              {/* Sibling Index */}
              {mediaInfo.siblings.length > 1 && (
                <span className="font-mono text-[11px] text-[#78716c] px-1">
                  {mediaInfo.current_index + 1} / {mediaInfo.siblings.length}
                </span>
              )}

              {/* Hairline Divider */}
              <div className="w-[1px] h-4 bg-[#292524]" />

              {/* Zoom Out */}
              <button
                onClick={() => setZoom((z) => Math.max(0.5, z - 0.25))}
                title="Zoom Out (-)"
                className="p-1.5 rounded-full hover:bg-[#24201d] hover:text-[#f5f5f4] transition-colors"
              >
                <ZoomOut className="w-4 h-4" />
              </button>

              {/* Zoom Reset / Current Scale */}
              <button
                onClick={() => {
                  setZoom(1.0);
                  setPan({ x: 0, y: 0 });
                }}
                title="Reset to 100% (0)"
                className="font-mono text-[11px] text-[#a8a29e] hover:text-[#f5f5f4] px-1 py-0.5 rounded transition-colors"
              >
                {Math.round(zoom * 100)}%
              </button>

              {/* Zoom In */}
              <button
                onClick={() => setZoom((z) => Math.min(8.0, z + 0.25))}
                title="Zoom In (+)"
                className="p-1.5 rounded-full hover:bg-[#24201d] hover:text-[#f5f5f4] transition-colors"
              >
                <ZoomIn className="w-4 h-4" />
              </button>

              {/* Rotate */}
              <button
                onClick={() => setRotation((r) => (r + 90) % 360)}
                title="Rotate 90° (R)"
                className="p-1.5 rounded-full hover:bg-[#24201d] hover:text-[#f5f5f4] transition-colors"
              >
                <RotateCw className="w-4 h-4" />
              </button>

              {/* Fullscreen */}
              <button
                onClick={toggleFullscreen}
                title="Fullscreen (F)"
                className="p-1.5 rounded-full hover:bg-[#24201d] hover:text-[#f5f5f4] transition-colors"
              >
                {isFullscreen ? <Minimize2 className="w-4 h-4" /> : <Maximize2 className="w-4 h-4" />}
              </button>

              {/* Hairline Divider */}
              <div className="w-[1px] h-4 bg-[#292524]" />

              {/* OPEN IN PRISM BUTTON */}
              <button
                onClick={handleOpenInPrism}
                disabled={isOpeningInPrism}
                title="Open in Prism App (Enter / O)"
                className="flex items-center gap-1.5 px-3.5 py-1.5 rounded-full bg-[#f5f5f4] hover:bg-white text-[#0c0a09] font-medium text-xs tracking-tight shadow-[0_0_15px_rgba(245,245,244,0.15)] active:scale-95 transition-all"
              >
                <Sparkles className="w-3.5 h-3.5 fill-current text-[#0c0a09]" />
                <span className="font-semibold">{isOpeningInPrism ? 'Opening...' : 'Open in Prism'}</span>
              </button>
            </div>
          )}
        </div>
      )}
    </div>
  );
};
