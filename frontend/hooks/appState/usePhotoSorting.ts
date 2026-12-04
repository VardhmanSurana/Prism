import { useMemo, useRef, useCallback } from 'react';
import { Photo, ViewMode, SearchFilters, SortMode } from '../../types';

interface UsePhotoSortingProps {
  photos: Photo[];
  currentView: ViewMode;
  activeFilters: SearchFilters | null;
  sortMode: SortMode;
  contextPhotos: Photo[] | null;
  selectedPhoto: Photo | null;
  onFetchPhotos: () => void;
  onSetContextPhotos: (photos: Photo[] | null) => void;
}

/**
 * usePhotoSorting - Hook managing photo sorting.
 */
export function usePhotoSorting({
  photos,
  currentView,
  activeFilters,
  sortMode,
  contextPhotos,
  selectedPhoto,
  onFetchPhotos,
  onSetContextPhotos
}: UsePhotoSortingProps) {
  const scrollRef = useRef<HTMLDivElement>(null);
  const isScrollingRef = useRef(false);

  /**
   * displayedPhotos - Performs displayed photos.
   */
  const displayedPhotos = useMemo(() => {
    const isTrashView = currentView === 'trash';
    const isLockedView = currentView === 'locked';
    const isGalleryView = currentView === 'gallery';
    const isFavoritesView = currentView === 'favorites';

    const startDate = activeFilters?.startDate ? new Date(activeFilters.startDate) : null;
    const endDate = activeFilters?.endDate ? new Date(activeFilters.endDate) : null;
    const locationFilter = activeFilters?.location?.toLowerCase() ?? null;
    const queryFilter = activeFilters?.query && !activeFilters?.location && !activeFilters?.startDate
      ? activeFilters.query.toLowerCase()
      : null;

    const result: Photo[] = [];
    for (let i = 0; i < photos.length; i++) {
      const p = photos[i];

      const isLocked = p.isLocked || p.is_locked;
      const isTrash = p.isTrash || p.is_trash;

      if (isTrashView) {
        if (!isTrash) continue;
      } else {
        if (isTrash) continue;
      }

      if (isLockedView) {
        if (!isLocked) continue;
      } else if (isGalleryView) {
        if (isLocked) continue;
      }

      if (isFavoritesView && !(p.isFavorite || p.is_favorite)) continue;

      if (locationFilter && !p.location?.toLowerCase().includes(locationFilter)) continue;
      if (startDate && new Date(p.date) < startDate) continue;
      if (endDate && new Date(p.date) > endDate) continue;
      if (queryFilter) {
        const loc = p.location?.toLowerCase() ?? '';
        const cap = p.caption?.toLowerCase() ?? '';
        const url = p.url.toLowerCase();
        if (!loc.includes(queryFilter) && !cap.includes(queryFilter) && !url.includes(queryFilter)) continue;
      }

      result.push(p);
    }

    if (sortMode === 'newest') {
      return result.sort((a, b) => (b.dateTimestamp ?? new Date(b.date).getTime()) - (a.dateTimestamp ?? new Date(a.date).getTime()));
    }
    if (sortMode === 'oldest') {
      return result.sort((a, b) => (a.dateTimestamp ?? new Date(a.date).getTime()) - (b.dateTimestamp ?? new Date(b.date).getTime()));
    }
    if (sortMode === 'added') {
      return result.sort((a, b) => (b.uploadDateTimestamp ?? new Date(b.uploadDate ?? '').getTime()) - (a.uploadDateTimestamp ?? new Date(a.uploadDate ?? '').getTime()));
    }
    return result;
  }, [currentView, activeFilters, photos, sortMode]);

  /**
   * handleScroll - Handles scroll.
   */
  const handleScroll = useCallback(() => {
    if (!isScrollingRef.current) {
      isScrollingRef.current = true;
      requestAnimationFrame(() => {
        const start = performance.now();
        if (scrollRef.current) {
          const { scrollTop, scrollHeight, clientHeight } = scrollRef.current;
          if (scrollTop + clientHeight >= scrollHeight - 500) {
            onFetchPhotos();
          }
        }
        const duration = performance.now() - start;
        if (duration > 8) {
          console.log(`[perf] scrollHandler: ${duration.toFixed(1)}ms`);
        }
        isScrollingRef.current = false;
      });
    }
  }, [onFetchPhotos]);

  /**
   * handleNextPhoto - Handles next photo.
   */
  const handleNextPhoto = useCallback(() => {
    if (!selectedPhoto) return null;
    const photoList = contextPhotos || displayedPhotos;
    const idx = photoList.findIndex(p =>
      String(p.id) === String(selectedPhoto.id) ||
      Boolean(p.uuid && selectedPhoto.uuid && String(p.uuid) === String(selectedPhoto.uuid))
    );
    if (idx !== -1 && idx < photoList.length - 1) return photoList[idx + 1];
    return null;
  }, [selectedPhoto, contextPhotos, displayedPhotos]);

  /**
   * handlePrevPhoto - Handles prev photo.
   */
  const handlePrevPhoto = useCallback(() => {
    if (!selectedPhoto) return null;
    const photoList = contextPhotos || displayedPhotos;
    const idx = photoList.findIndex(p =>
      String(p.id) === String(selectedPhoto.id) ||
      Boolean(p.uuid && selectedPhoto.uuid && String(p.uuid) === String(selectedPhoto.uuid))
    );
    if (idx > 0) return photoList[idx - 1];
    return null;
  }, [selectedPhoto, contextPhotos, displayedPhotos]);

  return {
    scrollRef,
    displayedPhotos,
    handleScroll,
    handleNextPhoto,
    handlePrevPhoto,
    contextPhotos,
    setContextPhotos: onSetContextPhotos
  };
}
