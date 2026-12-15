import React, { useState, useEffect, useRef, useCallback, useMemo } from 'react';
import { motion, AnimatePresence } from 'framer-motion';
import { ZoomIn, ZoomOut } from 'lucide-react';
import { Photo } from '@/types';
import { API_BASE, resolveUrl, withMediaToken } from '@/constants';
import { eventService } from '@/services/EventService';
import { customConfirm } from '@/services/ConfirmService';
import { showToast } from '@/services/ToastService';

import { useLightboxGestures } from '@/hooks/useLightboxGestures';
import { useImageHighRes } from '@/hooks/useImageHighRes';
import { useZoomShortcuts } from '@/hooks/useZoomShortcuts';
import { useSlideshow } from '@/hooks/useSlideshow';
import { useTelemetry } from '@/hooks/useTelemetry';
import { useFocusTrap } from '@/hooks/useFocusTrap';

import { InfoPanel } from './lightbox/InfoPanel';
import { Toolbar } from './lightbox/Toolbar';
import { NavigationArrows } from './lightbox/NavigationArrows';
import { ImageDisplay } from './lightbox/ImageDisplay';
import { Filmstrip } from './lightbox/Filmstrip';
import { VideoPlayer } from './lightbox/VideoPlayer';
import { SlideshowControls } from './lightbox/SlideshowControls';
import { FaceTaggingOverlay } from './lightbox/FaceTaggingOverlay';
import { usePeopleSettingsStore } from '../../store/peopleSettingsStore';
import { TextActionsOverlay } from './lightbox/TextActionsOverlay';
import { EditingMode } from '@/components/Editor/ImageEditor/EditingMode';
import { MobileEditor } from '@/components/Editor/mobile/MobileEditor';
import { VideoEditorMode } from '@/components/Editor/VideoEditor/VideoEditorMode';
import { usePlatform } from '@/hooks/usePlatform';
import { useSearchParams } from 'react-router-dom';

interface LightboxProps {
  photo: Photo;
  photos?: Photo[];
  onClose: () => void;
  onNext: () => void;
  onPrev: () => void;
  onPhotoSelect?: (photo: Photo) => void;
  onRemoveFromAlbum?: () => void;
  onSetAsCover?: () => void;
  onToggleFavorite?: (id: string | number) => void;
  onShare?: (photo: Photo) => void;
}

/** Cinematic enter/exit variants for slideshow transitions. */
const slideVariants = {
  fade: {
    initial: { opacity: 0 },
    animate: { opacity: 1 },
    exit: { opacity: 0 },
  },
  slide: {
    initial: { opacity: 0, x: 48 },
    animate: { opacity: 1, x: 0 },
    exit: { opacity: 0, x: -48 },
  },
  'ken-burns': {
    initial: { opacity: 0, scale: 1.04 },
    animate: { opacity: 1, scale: 1 },
    exit: { opacity: 0, scale: 0.98 },
  },
};

/**
 * Lightbox - Renders lightbox.
 */
export const Lightbox: React.FC<LightboxProps> = ({
  photo,
  photos,
  onClose,
  onNext,
  onPrev,
  onPhotoSelect,
  onRemoveFromAlbum,
  onSetAsCover,
  onToggleFavorite,
  onShare,
}) => {
  const [showInfo, setShowInfo] = useState(false);
  const [metadata, setMetadata] = useState<Photo | null>(null);
  const [lastNavDir, setLastNavDir] = useState<'prev' | 'next' | null>(null);
  const [searchParams, setSearchParams] = useSearchParams();
  const isEditing = searchParams.get('mode') === 'edit';

  const setIsEditing = useCallback((editing: boolean) => {
    const photoKey = photo.uuid || photo.id;
    if (editing) {
      setSearchParams({ photo: String(photoKey), mode: 'edit' });
    } else {
      setSearchParams({ photo: String(photoKey) });
    }
  }, [photo.uuid, photo.id, setSearchParams]);
  const [isNLEOpen, setIsNLEOpen] = useState(false);
  const [editedPhotoUrl, setEditedPhotoUrl] = useState<string | null>(null);
  const defaultShowFaces = usePeopleSettingsStore((s) => s.showFaceBoxesInLightbox);
  const [isFaceTaggingActive, setIsFaceTaggingActive] = useState(defaultShowFaces);
  const [hoveredPersonId, setHoveredPersonId] = useState<number | null>(null);
  const [isRescanningFaces, setIsRescanningFaces] = useState(false);
  const [facesRevision, setFacesRevision] = useState(0);
  useEffect(() => {
    setIsFaceTaggingActive(defaultShowFaces);
  }, [defaultShowFaces]);
  const [isOcrActive, setIsOcrActive] = useState(false);
  const [hasFaces, setHasFaces] = useState(false);
  const lightboxRef = useRef<HTMLDivElement>(null);
  useFocusTrap(true, lightboxRef, onClose);

  const { logAction, logError } = useTelemetry();

  /**
   * unloadInpaintModels - Performs unload inpaint models.
   */
  const unloadInpaintModels = useCallback(() => {
    fetch(`${API_BASE}/api/v1/photos/inpaint/unload`, { method: 'POST' }).catch(() => {});
  }, []);

  // Note: handlePrev/handleNext are intentionally wired to opposite parent callbacks
  // so arrow/swipe direction matches the reversed filmstrip (oldest → newest L→R).
  /**
   * handlePrev - Handles prev.
   */
  const handlePrev = useCallback(() => {
    setLastNavDir('prev');
    logAction('Lightbox', 'navigate_prev', { photoId: photo.id });
    onPrev();
  }, [onPrev, logAction, photo.id]);

  /**
   * handleNext - Handles next.
   */
  const handleNext = useCallback(() => {
    setLastNavDir('next');
    logAction('Lightbox', 'navigate_next', { photoId: photo.id });
    onNext();
  }, [onNext, logAction, photo.id]);

  const isVideo = photo.type === 'video' || photo.file_type === 'video';
  // Playback state reported by the player, tagged with the photo it belongs to
  // so a stale "playing" cannot leak across navigation.
  const [videoPlayback, setVideoPlayback] = useState<{
    photoId: Photo['id'];
    playing: boolean;
  } | null>(null);
  const isVideoPlaying = isVideo && videoPlayback?.photoId === photo.id && videoPlayback.playing;

  const highRes = useImageHighRes({ photo });
  const { isMobile } = usePlatform();
  useZoomShortcuts();

  const currentIndex = useMemo(
    () => photos ? photos.findIndex((p) => String(p.id) === String(photo.id)) : 0,
    [photos, photo.id],
  );

  const totalCount = photos?.length ?? 0;
  const canStartSlideshow = totalCount > 1;

  // Slideshow advance: visual "next" (right) with optional loop.
  // handleNext increases index in the source list; at photos.length - 1 we jump to the first photo (index 0) when looping.
  /**
   * advanceSlideshow - Performs advance slideshow.
   */
  const advanceSlideshow = useCallback(() => {
    if (!photos || photos.length <= 1) return;

    if (currentIndex < photos.length - 1) {
      handleNext();
      return;
    }

    // At the "end" of the visual forward direction (index photos.length - 1).
    // Access loop via ref-less path: stop is handled after hook is created — see effect below.
    // We use a module-level pattern via slideshow ref set after hook init.
    slideshowAdvanceAtEndRef.current();
  }, [photos, currentIndex, handleNext]);

  /**
   * slideshowAdvanceAtEndRef - Performs slideshow advance at end ref.
   */
  const slideshowAdvanceAtEndRef = useRef<() => void>(() => {});

  const {
    isActive: slideshowActive,
    isPlaying: slideshowPlaying,
    intervalMs: slideshowIntervalMs,
    setIntervalMs: setSlideshowIntervalMs,
    loop: slideshowLoop,
    setLoop: setSlideshowLoop,
    transition: slideshowTransition,
    setTransition: setSlideshowTransition,
    progress: slideshowProgress,
    musicEnabled,
    setMusicEnabled,
    musicVolume,
    setMusicVolume,
    musicName,
    setMusicFile,
    start: startSlideshow,
    stop: stopSlideshow,
    togglePlay: toggleSlideshowPlay,
    setIsPlaying: setSlideshowPlaying,
  } = useSlideshow({
    onAdvance: advanceSlideshow,
    pauseTimer: isVideo,
    mediaKey: photo.id,
  });

  const {
    containerRef, zoomScale, setZoomScale, offset, isDragging, resetInteraction,
    handleDoubleClick, handlePointerDown, handlePointerMove, handlePointerUp
  } = useLightboxGestures({ onNext: handleNext, onPrev: handlePrev, disabled: isVideo || slideshowActive });

  // Keep end-of-list handler in sync with loop flag and photo list.
  useEffect(() => {
    slideshowAdvanceAtEndRef.current = () => {
      if (slideshowLoop && photos && photos.length > 0) {
        setLastNavDir('next');
        onPhotoSelect?.(photos[0]);
      } else {
        setSlideshowPlaying(false);
      }
    };
  }, [slideshowLoop, setSlideshowPlaying, photos, onPhotoSelect]);

  /**
   * handleStartSlideshow - Handles start slideshow.
   */
  const handleStartSlideshow = useCallback(() => {
    if (!canStartSlideshow) return;
    logAction('Lightbox', 'start_slideshow', { photoId: photo.id, totalCount });
    setShowInfo(false);
    resetInteraction();
    startSlideshow();
  }, [canStartSlideshow, resetInteraction, startSlideshow, logAction, photo.id, totalCount]);

  /**
   * handleStopSlideshow - Handles stop slideshow.
   */
  const handleStopSlideshow = useCallback(() => {
    logAction('Lightbox', 'stop_slideshow');
    stopSlideshow();
  }, [stopSlideshow, logAction]);

  /**
   * handleVideoEnded - Handles video ended.
   */
  const handleVideoEnded = useCallback(() => {
    if (slideshowActive && slideshowPlaying) {
      advanceSlideshow();
    }
  }, [slideshowActive, slideshowPlaying, advanceSlideshow]);

  useEffect(() => {
    resetInteraction();
    setEditedPhotoUrl(null);
    setMetadata(null);
    setIsFaceTaggingActive(false);
    setIsOcrActive(false);
  }, [photo.id, resetInteraction]);

  // Check if photo has detected faces
  useEffect(() => {
    if (isVideo) {
      setHasFaces(false);
      return;
    }
    if (photo.people && photo.people.length > 0) {
      setHasFaces(true);
      return;
    }
    let isCurrent = true;
    fetch(`${API_BASE}/api/v1/photos/${photo.id}/faces`)
      .then((res) => (res.ok ? res.json() : { faces: [] }))
      .then((data) => {
        if (isCurrent) {
          setHasFaces(Array.isArray(data.faces) && data.faces.length > 0);
        }
      })
      .catch(() => {
        if (isCurrent) setHasFaces(false);
      });
    return () => {
      isCurrent = false;
    };
  }, [photo.id, photo.people, isVideo]);

  const prevBlobUrlRef = useRef<string | null>(null);
  useEffect(() => {
    if (prevBlobUrlRef.current && prevBlobUrlRef.current !== editedPhotoUrl) {
      URL.revokeObjectURL(prevBlobUrlRef.current);
    }
    prevBlobUrlRef.current = editedPhotoUrl?.startsWith('blob:') ? editedPhotoUrl : null;
  }, [editedPhotoUrl]);

  useEffect(() => {
    return () => {
      if (prevBlobUrlRef.current) {
        URL.revokeObjectURL(prevBlobUrlRef.current);
        prevBlobUrlRef.current = null;
      }
    };
  }, [photo.id]);

  /**
   * fetchMetadata - Retrieves fetch metadata.
   */
  const fetchMetadata = useCallback(async () => {
    try {
      const res = await fetch(`${API_BASE}/api/v1/photos/${photo.id}/metadata`);
      const data = await res.json();
      setMetadata(data);
    } catch (e) {
      console.error("Failed to fetch metadata", e);
    }
  }, [photo.id]);

  useEffect(() => {
    setMetadata(null);
  }, [photo.id]);

  useEffect(() => {
    if (showInfo) {
      fetchMetadata();
    }
  }, [showInfo, fetchMetadata]);

  const handleRescanFaces = useCallback(async () => {
    if (isVideo || isRescanningFaces) return;
    logAction('Lightbox', 'rescan_faces', { photoId: photo.id });
    setIsRescanningFaces(true);
    try {
      const res = await fetch(`${API_BASE}/api/v1/people/scan/${photo.id}`, {
        method: 'POST',
      });
      if (res.ok) {
        const data = await res.json();
        setHasFaces((data.faces_detected ?? 0) > 0);
        setFacesRevision((v) => v + 1);
        await fetchMetadata();
      }
    } catch (e) {
      logError('Lightbox', 'rescan_faces_failed', e, { photoId: photo.id });
    } finally {
      setIsRescanningFaces(false);
    }
  }, [isVideo, isRescanningFaces, photo.id, fetchMetadata, logAction, logError]);

  /**
   * handleTrash - Handles trash.
   */
  const handleTrash = useCallback(async () => {
    logAction('Lightbox', 'trash', { photoId: photo.id });
    if (!await customConfirm('Move this photo to trash?', 'Confirm Trash')) return;

    try {
      const res = await fetch(`${API_BASE}/api/v1/photos/${photo.id}/trash`, {
        method: 'POST',
      });
      if (res.ok) {
        eventService.emit('photo_trashed', { type: 'photo_trashed', photoId: photo.id });
        onClose();
      } else {
        logError('Lightbox', 'trash_failed', new Error('API failed'), { photoId: photo.id });
      }
    } catch (e) {
      logError('Lightbox', 'trash_failed', e, { photoId: photo.id });
    }
  }, [photo.id, onClose, logAction, logError]);

  /**
   * handleToggleFavorite - Handles toggle favorite.
   */
  const handleToggleFavorite = useCallback(() => {
    logAction('Lightbox', 'toggle_favorite', { photoId: photo.id });
    onToggleFavorite?.(photo.id);
  }, [photo.id, onToggleFavorite, logAction]);

  /**
   * handleRenamePhoto - Renames the current photo by stem (the server keeps
   * the extension and updates the file on disk plus the DB row). Resolves
   * null on success after propagating the new name to the selected photo and
   * the gallery; resolves an error message otherwise.
   */
  const handleRenamePhoto = useCallback(async (stem: string): Promise<string | null> => {
    logAction('Lightbox', 'rename', { photoId: photo.id });
    const key = photo.uuid || photo.id;
    try {
      const res = await fetch(`${API_BASE}/api/v1/photos/${key}/rename`, {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ filename_stem: stem }),
      });
      const text = await res.text().catch(() => '');
      let data: any = null;
      try { data = text ? JSON.parse(text) : null; } catch { /* plain-text error body */ }
      if (!res.ok) {
        const message =
          (typeof data?.error === 'string' && data.error) ||
          (typeof data?.message === 'string' && data.message) ||
          (data == null && text.trim()) ||
          `Failed to rename file (${res.status})`;
        logError('Lightbox', 'rename_failed', new Error(String(message)), { photoId: photo.id });
        return String(message);
      }
      const updated = data?.photo ?? {};
      const renamedPhoto: Photo = {
        ...photo,
        ...updated,
        id: updated.id ?? photo.id,
        uuid: updated.uuid ?? photo.uuid,
        filename: updated.filename ?? photo.filename,
        path: updated.path ?? photo.path,
        url: photo.url,
        isFavorite: photo.isFavorite,
      };
      onPhotoSelect?.(renamedPhoto);
      eventService.emit('photo_updated', { type: 'photo_updated', photo: renamedPhoto });
      if (showInfo) void fetchMetadata();
      showToast('File renamed', { variant: 'success' });
      return null;
    } catch (e) {
      logError('Lightbox', 'rename_failed', e, { photoId: photo.id });
      return 'Failed to rename file';
    }
  }, [photo, fetchMetadata, showInfo, onPhotoSelect, logAction, logError]);

  // Zero-Latency Preloading Strategy: warm exactly what the viewer renders
  // first for the neighbours — the disk-cached 2048px mid-tier image (or the
  // poster frame for videos). Prefetching full originals competed with the
  // current photo's download, and preloading a video file through `new Image()`
  // pulled the entire clip just to fail decoding it. The wait for
  // `highResStatus` matters on a cold cache: each 2048 is a server-side full
  // decode, and the neighbours must never delay the photo being opened.
  useEffect(() => {
    if (!photos || photos.length === 0) return;
    if (highRes.highResStatus === 'loading') return;
    const adjacentIndices = [currentIndex - 1, currentIndex + 1]
      .filter(idx => idx >= 0 && idx < photos.length);

    adjacentIndices.forEach(idx => {
      const target = photos[idx];
      if (!target) return;

      const key = target.uuid || target.id;
      if (!key) return;

      const isVideo = target.type === 'video' || target.file_type === 'video';
      const size = isVideo ? 800 : 2048;
      const buster = target.hash ? `&h=${target.hash}` : '';
      const url = withMediaToken(
        `${API_BASE}/api/v1/photos/${key}/thumbnail?size=${size}${buster}`
      );

      const img = new Image();
      img.src = url;
    });
  }, [photos, currentIndex, highRes.highResStatus]);

  // Copy Image Blob to OS Clipboard
  /**
   * handleCopyToClipboard - Handles copy image to clipboard.
   */
  const handleCopyToClipboard = useCallback(async () => {
    logAction('Lightbox', 'copy_to_clipboard', { photoId: photo.id });
    try {
      const rawImgUrl = editedPhotoUrl || highRes.highResUrl || photo.url || (photo.path ? `local://${photo.path}` : `${API_BASE}/api/v1/photos/${photo.id}/file`);
      const imgUrl = resolveUrl(rawImgUrl);
      const res = await fetch(imgUrl);
      const blob = await res.blob();
      await navigator.clipboard.write([
        new ClipboardItem({ [blob.type || 'image/png']: blob })
      ]);
      showToast('Copied to clipboard', { variant: 'success' });
    } catch (err) {
      logError('Lightbox', 'copy_to_clipboard_failed', err, { photoId: photo.id });
      showToast('Failed to copy image to clipboard', { variant: 'error' });
    }
  }, [editedPhotoUrl, highRes.highResUrl, photo, logAction, logError]);

  // Keyboard: slideshow-aware & shortcut overlay ('?')
  useEffect(() => {
    /**
     * handleKey - Handles key.
     */
    const handleKey = (e: KeyboardEvent) => {
      if (isEditing || isNLEOpen) return;

      const target = e.target as HTMLElement | null;
      const tag = target?.tagName;
      if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || tag === 'BUTTON') return;
      if (target?.isContentEditable) return;
      if (target?.closest?.('[role="slider"], [role="button"]')) return;

      // Slideshow mode bindings
      if (slideshowActive) {
        if (e.key === 'Escape') {
          e.preventDefault();
          handleStopSlideshow();
          return;
        }
        if (e.key === ' ' || e.key === 'Spacebar') {
          e.preventDefault();
          toggleSlideshowPlay();
          return;
        }
        if (e.key === 'ArrowRight' && zoomScale === 1) {
          e.preventDefault();
          handleNext();
          return;
        }
        if (e.key === 'ArrowLeft' && zoomScale === 1) {
          e.preventDefault();
          handlePrev();
          return;
        }
        return;
      }

      if (e.key === 'Escape') {
        e.preventDefault();
        if (isOcrActive) {
          setIsOcrActive(false);
          return;
        }
        if (isFaceTaggingActive) {
          setIsFaceTaggingActive(false);
          return;
        }
        onClose();
      }
      if ((e.key === 's' || e.key === 'S') && canStartSlideshow) {
        e.preventDefault();
        handleStartSlideshow();
        return;
      }
      if ((e.key === 't' || e.key === 'T') && !isVideo && !isEditing && !isNLEOpen) {
        e.preventDefault();
        setIsOcrActive(prev => !prev);
        return;
      }
      if (e.key === 'ArrowRight') {
        // A playing video owns the arrows for scrubbing.
        if (isVideoPlaying) return;
        e.preventDefault();
        handleNext();
        return;
      }
      if (e.key === 'ArrowLeft') {
        if (isVideoPlaying) return;
        e.preventDefault();
        handlePrev();
        return;
      }
    };
    window.addEventListener('keydown', handleKey);
    return () => window.removeEventListener('keydown', handleKey);  }, [onClose, handleNext, handlePrev, zoomScale, isEditing, isNLEOpen, isVideo,
    slideshowActive, toggleSlideshowPlay, handleStopSlideshow, handleStartSlideshow,
    canStartSlideshow, isFaceTaggingActive, isOcrActive, isVideoPlaying,
  ]);

  // Stop slideshow when entering editor
  useEffect(() => {
    if ((isEditing || isNLEOpen) && slideshowActive) {
      handleStopSlideshow();
    }
  }, [isEditing, isNLEOpen, slideshowActive, handleStopSlideshow]);

  const aspect = useMemo(
    () => (photo.width && photo.height ? photo.width / photo.height : null),
    [photo.width, photo.height],
  );

  /**
   * displayContainerStyle - Performs display container style.
   */
  const displayContainerStyle = useMemo<React.CSSProperties>(() => ({
    aspectRatio: aspect ? `${aspect}` : undefined,
    width: '100%',
    height: '100%',
    maxWidth: '100%',
    maxHeight: '100%',
  }), [aspect]);

  /**
   * editingSrc - Performs editing src.
   */
  const editingSrc = useMemo(() => {
    const raw = editedPhotoUrl || highRes.highResUrl || (photo.path ? `local://${photo.path}` : photo.url) || `/api/v1/photos/${photo.id}/file`;
    if (!raw) return '';
    if (raw.startsWith('blob:') || raw.startsWith('data:')) return raw;
    const resolved = resolveUrl(raw);
    const sep = resolved.includes('?') ? '&' : '?';
    return `${resolved}${sep}nocache=${photo.id}`;
  }, [photo.id, photo.url, photo.path, editedPhotoUrl, highRes.highResUrl]);

  const variants = slideVariants[slideshowTransition] ?? slideVariants.fade;
  const useKenBurns =
    slideshowActive &&
    slideshowPlaying &&
    slideshowTransition === 'ken-burns' &&
    !isVideo;

  const chromeHidden = slideshowActive;

  return (
    <motion.div
      ref={lightboxRef}
      role="dialog"
      aria-modal="true"
      aria-label="Photo Viewer"
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
      exit={{ opacity: 0 }}
      transition={{ duration: 0.08 }}
      className="fixed inset-0 z-50 flex flex-col bg-[#151312] overflow-hidden"
    >
      {/* Top toolbar — hidden during slideshow for distraction-free viewing */}
      {!chromeHidden && (
        <Toolbar
          photo={photo}
          highResStatus={highRes.highResStatus}
          showInfo={showInfo}
          currentIndex={currentIndex}
          slideshowActive={slideshowActive}
          canStartSlideshow={canStartSlideshow}
          faceTaggingActive={isFaceTaggingActive}
          ocrActive={isOcrActive}
          onClose={onClose}
          onRename={handleRenamePhoto}
          onToggleShowInfo={() => setShowInfo(!showInfo)}
          onToggleFavorite={handleToggleFavorite}
          onEdit={() => {
            const video = photo.type === 'video' || photo.file_type === 'video';
            logAction('Lightbox', video ? 'open_video_editor' : 'open_image_editor', { photoId: photo.id });
            if (video) {
              setIsNLEOpen(true);
            } else {
              setIsEditing(true);
            }
          }}
          onTrash={handleTrash}
          onRemoveFromAlbum={onRemoveFromAlbum}
          onSetAsCover={onSetAsCover}
          onStartSlideshow={handleStartSlideshow}
          onToggleFaceTagging={hasFaces ? () => { logAction('Lightbox', 'toggle_face_tagging', { photoId: photo.id }); setIsFaceTaggingActive(prev => !prev); } : undefined}
          onToggleOcr={!isVideo ? () => { logAction('Lightbox', 'toggle_ocr', { photoId: photo.id }); setIsOcrActive(prev => !prev); } : undefined}
          onCopyImageToClipboard={handleCopyToClipboard}
          onShare={onShare ? () => onShare(photo) : undefined}
          hasFaces={hasFaces}
          onRescanFaces={!isVideo ? handleRescanFaces : undefined}
          isRescanningFaces={isRescanningFaces}
        />
      )}

      {/* Main content area */}
      <div className="flex-1 flex overflow-hidden min-h-0 relative">
        {showInfo && !chromeHidden && (
          <InfoPanel
            photo={photo}
            metadata={metadata}
            onMetadataUpdated={fetchMetadata}
            hasFaces={hasFaces}
            isFaceTaggingActive={isFaceTaggingActive}
            onToggleFaceTagging={() => setIsFaceTaggingActive((v) => !v)}
            onRescanFaces={!isVideo ? handleRescanFaces : undefined}
            onHoverPerson={setHoveredPersonId}
          />
        )}

        <div
          ref={containerRef}
          className="flex-1 relative flex items-center justify-center overflow-hidden touch-none group"
          onDoubleClick={!isVideo && !slideshowActive ? handleDoubleClick : undefined}
          onPointerDown={!isVideo && !slideshowActive ? handlePointerDown : undefined}
          onPointerMove={!isVideo && !slideshowActive ? handlePointerMove : undefined}
          onPointerUp={!isVideo && !slideshowActive ? handlePointerUp : undefined}
          onPointerCancel={!isVideo && !slideshowActive ? handlePointerUp : undefined}
        >
          <AnimatePresence mode="wait" initial={false}>
            <motion.div
              key={photo.id}
              style={displayContainerStyle}
              className={`relative bg-transparent ${
                !slideshowActive && lastNavDir === 'prev'
                  ? 'animate-slide-from-left'
                  : !slideshowActive && lastNavDir === 'next'
                  ? 'animate-slide-from-right'
                  : ''
              }`}
              initial={slideshowActive ? variants.initial : false}
              animate={slideshowActive ? variants.animate : undefined}
              exit={slideshowActive ? variants.exit : undefined}
              transition={
                slideshowActive
                  ? { duration: 0.55, ease: [0.16, 1, 0.3, 1] }
                  : undefined
              }
            >
              {isVideo && !isNLEOpen ? (
                <VideoPlayer
                  photo={photo}
                  onClose={slideshowActive ? undefined : onClose}
                  autoPlay={slideshowActive ? slideshowPlaying : true}
                  onEnded={handleVideoEnded}
                  hideControls={slideshowActive}
                  onPlayingChange={(playing) =>
                    setVideoPlayback({ photoId: photo.id, playing })
                  }
                />
              ) : (
                <ImageDisplay
                  photo={photo}
                  zoomScale={zoomScale}
                  offset={offset}
                  isDragging={isDragging}
                  highResStatus={highRes.highResStatus}
                  currentHighResUrl={editedPhotoUrl || highRes.currentHighResUrl}
                  kenBurns={useKenBurns}
                />
              )}

              {/* Text Actions Overlay */}
              {isOcrActive && !isVideo && (
                <TextActionsOverlay
                  photo={photo}
                  onClose={() => setIsOcrActive(false)}
                  onOcrComplete={fetchMetadata}
                  containerRef={containerRef}
                  zoomScale={zoomScale}
                  offset={offset}
                />
              )}

              {/* Face Tagging & Hover Overlay */}
              {!isVideo && (isFaceTaggingActive || hasFaces) && (
                <FaceTaggingOverlay
                  photo={photo}
                  isTaggingMode={isFaceTaggingActive}
                  highlightedPersonId={hoveredPersonId}
                  refreshKey={facesRevision}
                  onClose={() => setIsFaceTaggingActive(false)}
                  onTagUpdated={fetchMetadata}
                  containerRef={containerRef}
                  zoomScale={zoomScale}
                  offset={offset}
                />
              )}
            </motion.div>
          </AnimatePresence>

          {!chromeHidden && (
            <NavigationArrows
              zoomScale={zoomScale}
              currentIndex={currentIndex}
              totalCount={totalCount}
              onPrev={handlePrev}
              onNext={handleNext}
            />
          )}

          {/* Floating Zoom Controls at bottom right */}
          {!chromeHidden && !isVideo && (
            <div
              className="absolute bottom-6 right-6 z-30 pointer-events-auto"
              onPointerDown={(e) => e.stopPropagation()}
              onPointerMove={(e) => e.stopPropagation()}
              onPointerUp={(e) => e.stopPropagation()}
              onClick={(e) => e.stopPropagation()}
              onDoubleClick={(e) => e.stopPropagation()}
            >
              <div className="flex items-center gap-1 bg-[#1d1b1a]/90 backdrop-blur-xl border border-white/10 rounded-full shadow-2xl px-2.5 py-1 text-white">
                <button
                  type="button"
                  onClick={(e) => {
                    e.stopPropagation();
                    setZoomScale(Math.max(0.1, zoomScale - 0.5));
                  }}
                  className="p-1.5 rounded-full hover:bg-white/10 text-zinc-400 hover:text-[#f5f0ed] transition-colors cursor-pointer"
                  title="Zoom Out (-)"
                >
                  <ZoomOut size={15} />
                </button>
                <button
                  type="button"
                  onClick={(e) => {
                    e.stopPropagation();
                    resetInteraction();
                  }}
                  className="px-2.5 py-0.5 text-xs font-mono text-zinc-300 hover:text-white hover:bg-white/10 rounded-full transition-colors tabular-nums cursor-pointer"
                  title="Reset Zoom to Fit"
                >
                  {zoomScale === 1 ? 'Fit' : `${Math.round(zoomScale * 100)}%`}
                </button>
                <button
                  type="button"
                  onClick={(e) => {
                    e.stopPropagation();
                    setZoomScale(Math.min(10, zoomScale + 0.5));
                  }}
                  className="p-1.5 rounded-full hover:bg-white/10 text-zinc-400 hover:text-[#f5f0ed] transition-colors cursor-pointer"
                  title="Zoom In (+)"
                >
                  <ZoomIn size={15} />
                </button>
                {zoomScale !== 1 && (
                  <button
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation();
                      resetInteraction();
                    }}
                    className="ml-1 px-2 py-0.5 text-[11px] font-mono text-[#e5a93c] hover:bg-[#e5a93c]/15 rounded-full transition-colors cursor-pointer"
                    title="Reset Zoom"
                  >
                    Reset
                  </button>
                )}
              </div>
            </div>
          )}

          {slideshowActive && (
            <SlideshowControls
              isPlaying={slideshowPlaying}
              progress={isVideo ? 0 : slideshowProgress}
              intervalMs={slideshowIntervalMs}
              loop={slideshowLoop}
              transition={slideshowTransition}
              musicEnabled={musicEnabled}
              musicVolume={musicVolume}
              musicName={musicName}
              currentIndex={currentIndex}
              totalCount={totalCount}
              onTogglePlay={toggleSlideshowPlay}
              onStop={handleStopSlideshow}
              onSetIntervalMs={setSlideshowIntervalMs}
              onSetLoop={setSlideshowLoop}
              onSetTransition={setSlideshowTransition}
              onSetMusicEnabled={setMusicEnabled}
              onSetMusicVolume={setMusicVolume}
              onPickMusic={setMusicFile}
              onPrev={handlePrev}
              onNext={handleNext}
            />
          )}
        </div>

      </div>

      {/* Filmstrip — hidden during slideshow */}
      {!chromeHidden && photos && photos.length > 1 ? (
        <Filmstrip
          photos={photos}
          currentPhotoId={photo.id}
          onSelect={onPhotoSelect || (() => {})}
        />
      ) : null}

      {/* NLE Video Editor overlay */}
      {isNLEOpen && (
        <VideoEditorMode
          photo={photo}
          onClose={() => setIsNLEOpen(false)}
        />
      )}

      {/* Editing overlay */}
      {isEditing && isMobile && (
        <MobileEditor
          photo={photo}
          src={editingSrc}
          onClose={() => {
            setIsEditing(false);
          }}
          onSave={async (blob) => {
            const formData = new FormData();
            formData.append('file', blob, photo.filename || 'edited.jpg');
            formData.append('original_path', photo.path || '');
            formData.append('original_id', String(photo.id));
            formData.append('is_save_as', 'false');

            try {
              const res = await fetch(`${API_BASE}/api/v1/photos/upload-blob`, {
                method: 'POST',
                body: formData,
              });

              if (res.ok) {
                const updatedPhotoData = await res.json();
                const photoPayload = updatedPhotoData?.photo || updatedPhotoData;
                const blobUrl = URL.createObjectURL(blob);
                setEditedPhotoUrl(blobUrl);
                setIsEditing(false);
                if (onPhotoSelect) {
                  onPhotoSelect({
                    ...photo,
                    ...photoPayload,
                    hash: photoPayload.hash || String(Date.now()),
                    url: `${photoPayload.url || `/api/v1/photos/${photoPayload.id || photo.id}/thumbnail`}?h=${Date.now()}`,
                  });
                }
                eventService.emit('photo_updated', { type: 'photo_updated', photo: photoPayload });
              } else {
                console.error("Failed to save photo", await res.text());
              }
            } catch (e) {
              console.error("Error saving photo", e);
            }
          }}
        />
      )}

      {isEditing && !isMobile && (
        <EditingMode
          src={editingSrc}
          photoId={photo.id}
          onClose={() => {
            setIsEditing(false);
            unloadInpaintModels();
          }}
          onSave={async (blob, isSaveAs) => {
            const formData = new FormData();
            formData.append('file', blob, photo.filename || 'edited.jpg');
            formData.append('original_path', photo.path || '');
            formData.append('is_save_as', isSaveAs ? 'true' : 'false');

            if (isSaveAs) {
              const isTauriEnv = typeof window !== 'undefined' && Boolean((window as any).__TAURI_INTERNALS__ || (window as any).__TAURI__);
              if (isTauriEnv) {
                try {
                  const { save } = await import('@tauri-apps/plugin-dialog');
                  const saveAsPath = await save({
                    defaultPath: photo.filename || 'edited.jpg',
                    filters: [{ name: 'Image', extensions: ['jpg', 'jpeg', 'png', 'webp'] }]
                  });

                  if (!saveAsPath) {
                    return;
                  }
                  formData.append('save_as_path', saveAsPath);
                } catch (e) {
                  console.warn("Tauri dialog warning:", e);
                }
              }
            }

            try {
              const res = await fetch(`${API_BASE}/api/v1/photos/upload-blob`, {
                method: 'POST',
                body: formData,
              });

              if (res.ok) {
                const updatedPhotoData = await res.json();
                const blobUrl = URL.createObjectURL(blob);
                setEditedPhotoUrl(blobUrl);
                setIsEditing(false);
                unloadInpaintModels();
                if (onPhotoSelect) {
                  onPhotoSelect({
                    ...photo,
                    ...updatedPhotoData,
                    hash: updatedPhotoData.hash || String(Date.now()),
                    url: `${updatedPhotoData.url || `/api/v1/photos/${updatedPhotoData.id}/thumbnail`}?h=${Date.now()}`
                  });
                }
                eventService.emit('photo_updated', { type: 'photo_updated', photo: updatedPhotoData });
              } else {
                console.error("Failed to save photo", await res.text());
              }
            } catch (e) {
              console.error("Error saving photo", e);
            }
          }}
        />
      )}
    </motion.div>
  );
};
