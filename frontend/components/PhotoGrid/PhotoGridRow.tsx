import React, { useCallback } from 'react';
import { PhotoGridRowProps } from './types';
import { PhotoItem } from './PhotoItem';
import { ROW_PADDING } from './constants';

/**
 * PhotoGridRow - Renders photo grid row with Prism spacing and hero card propagation.
 */
export const PhotoGridRow = React.memo<PhotoGridRowProps>(({
  photos,
  isFull,
  selectedIds,
  isSelectionMode,
  rowHeight,
  rowPadding,
  onPhotoClick,
  onToggleSelection,
  virtualRowStart,
  virtualRowKey,
  virtualRowIndex,
  measureElement,
  dateKey,
  isRowHovered,
  onRowHover,
  focusedPhotoId,
  onPhotoFocus,
  heroPhotoId,
  layoutMode,
  onFavoriteToggle,
}) => {
  /**
   * handleMouseEnter - Handles mouse enter.
   */
  const handleMouseEnter = useCallback(() => onRowHover(dateKey), [dateKey, onRowHover]);
  /**
   * handleMouseLeave - Handles mouse leave.
   */
  const handleMouseLeave = useCallback(() => onRowHover(null), [onRowHover]);

  const gapClass = layoutMode === 'dense' ? 'gap-1.5' : 'gap-3 sm:gap-4';

  return (
    <div
      key={virtualRowKey}
      data-index={virtualRowIndex}
      ref={measureElement}
      className={`absolute top-0 left-0 w-full flex pl-4 sm:pl-8 pr-12 xl:pr-24 ${gapClass}`}
      style={{
        transform: `translateY(${virtualRowStart}px)`,
        height: `${rowHeight}px`,
        paddingBottom: `${ROW_PADDING}px`,
      }}
      onMouseEnter={handleMouseEnter}
      onMouseLeave={handleMouseLeave}
    >
      {photos.map((photo) => (
        <PhotoItem
          key={photo.id}
          photo={photo}
          isSelected={selectedIds.has(String(photo.id))}
          isSelectionMode={isSelectionMode}
          isFullRow={isFull}
          rowHeight={rowHeight}
          rowPadding={ROW_PADDING}
          onPhotoClick={onPhotoClick}
          onToggleSelection={onToggleSelection}
          isRowHovered={isRowHovered}
          isFocused={focusedPhotoId === String(photo.id)}
          onFocus={onPhotoFocus ? () => onPhotoFocus(String(photo.id)) : undefined}
          isEditorialHero={heroPhotoId != null && String(photo.id) === String(heroPhotoId)}
          layoutMode={layoutMode}
          onFavoriteToggle={onFavoriteToggle}
        />
      ))}
    </div>
  );
}, (prevProps, nextProps) => {
  if (prevProps.isFull !== nextProps.isFull) return false;
  if (prevProps.isSelectionMode !== nextProps.isSelectionMode) return false;
  if (prevProps.rowHeight !== nextProps.rowHeight) return false;
  if (prevProps.virtualRowStart !== nextProps.virtualRowStart) return false;
  if (prevProps.virtualRowIndex !== nextProps.virtualRowIndex) return false;
  if (prevProps.dateKey !== nextProps.dateKey) return false;
  if (prevProps.isRowHovered !== nextProps.isRowHovered) return false;
  if (prevProps.heroPhotoId !== nextProps.heroPhotoId) return false;
  if (prevProps.layoutMode !== nextProps.layoutMode) return false;
  if (prevProps.photos.length !== nextProps.photos.length) return false;

  const prevHasFocused = prevProps.photos.some(p => String(p.id) === prevProps.focusedPhotoId);
  const nextHasFocused = nextProps.photos.some(p => String(p.id) === nextProps.focusedPhotoId);
  if (prevHasFocused || nextHasFocused) {
    if (prevProps.focusedPhotoId !== nextProps.focusedPhotoId) return false;
  }

  for (let i = 0; i < prevProps.photos.length; i++) {
    const prevPhoto = prevProps.photos[i];
    const nextPhoto = nextProps.photos[i];
    if (prevPhoto.id !== nextPhoto.id) return false;
    // Favorite state and derived thumbnail/url/hash changes must repaint the
    // item, otherwise hearts and regenerated thumbnails stay stale.
    if (
      Boolean(prevPhoto.isFavorite ?? prevPhoto.is_favorite) !==
      Boolean(nextPhoto.isFavorite ?? nextPhoto.is_favorite)
    ) {
      return false;
    }
    if (prevPhoto.url !== nextPhoto.url) return false;
    if (prevPhoto.hash !== nextPhoto.hash) return false;
    if (prevPhoto.caption !== nextPhoto.caption) return false;
    if (Boolean(prevPhoto.isLocked ?? prevPhoto.is_locked) !== Boolean(nextPhoto.isLocked ?? nextPhoto.is_locked)) {
      return false;
    }
  }

  for (const photo of prevProps.photos) {
    const wasSelected = prevProps.selectedIds.has(String(photo.id));
    const isSelected = nextProps.selectedIds.has(String(photo.id));
    if (wasSelected !== isSelected) return false;
  }

  return true;
});

PhotoGridRow.displayName = 'PhotoGridRow';
