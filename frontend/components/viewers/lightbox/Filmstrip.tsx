import React, { useRef, useEffect, useMemo } from 'react';
import { Play } from 'lucide-react';
import { FilmstripProps } from './types';
import { resolveUrl } from '@/constants';

/**
 * Horizontal scrollable filmstrip of photo thumbnails.
 * Auto-centers the active thumbnail on selection change.
 *
 * Renders a window of ±80 items around the active photo (with spacer
 * placeholders preserving scroll geometry) so a large view doesn't pay a
 * thousands-of-nodes mount cost every time the lightbox opens.
 */
const WINDOW_HALF = 80;
const ITEM_STEP_PX = 54; // 48px item + 6px gap

export const Filmstrip: React.FC<FilmstripProps> = ({
  photos,
  currentPhotoId,
  onSelect,
}) => {
  const containerRef = useRef<HTMLDivElement>(null);
  const currentIdx = useMemo(
    () => photos.findIndex((p) => String(p.id) === String(currentPhotoId)),
    [photos, currentPhotoId],
  );

  const { start, end } = useMemo(() => {
    if (photos.length <= WINDOW_HALF * 2 + 1) {
      return { start: 0, end: photos.length };
    }
    return {
      start: Math.max(0, currentIdx - WINDOW_HALF),
      end: Math.min(photos.length, currentIdx + WINDOW_HALF + 1),
    };
  }, [photos.length, currentIdx]);

  const visible = useMemo(() => photos.slice(start, end), [photos, start, end]);

  useEffect(() => {
    if (!containerRef.current || currentIdx < 0) return;
    const container = containerRef.current;
    const child = container.querySelector<HTMLElement>(`[data-idx="${currentIdx}"]`);
    if (!child) return;

    const containerWidth = container.clientWidth;
    const childLeft = child.offsetLeft;
    const childWidth = child.clientWidth;
    const scrollTarget = childLeft - containerWidth / 2 + childWidth / 2;

    container.scrollTo({
      left: scrollTarget,
      behavior: 'smooth',
    });
  }, [currentIdx]);

  if (photos.length === 0) return null;

  return (
    <div className="shrink-0 bg-[#151312] border-t border-white/10">
      <div
        ref={containerRef}
        className="flex items-center gap-1.5 px-4 py-2.5 overflow-x-auto scrollbar-hide"
        style={{ scrollbarWidth: 'none', msOverflowStyle: 'none' }}
      >
        {start > 0 && (
          <div aria-hidden className="shrink-0" style={{ width: start * ITEM_STEP_PX }} />
        )}
        {visible.map((photo, windowPos) => {
          const idx = start + windowPos;
          const isActive = String(photo.id) === String(currentPhotoId);
          const thumbUrl = photo.url
            || `/api/v1/photos/${photo.uuid || photo.id}/thumbnail${photo.hash ? `?h=${photo.hash}` : ''}`;

          return (
            <button
              key={photo.id}
              data-idx={idx}
              onClick={() => onSelect(photo)}
              className={`relative shrink-0 rounded-lg overflow-hidden transition-all duration-150 cursor-pointer ${
                isActive
                  ? 'ring-2 ring-[#e5a93c] ring-offset-2 ring-offset-[#151312] scale-105 shadow-md'
                  : 'opacity-40 hover:opacity-85 hover:brightness-110'
              }`}
              style={{ width: 48, height: 48, position: 'relative' }}
              title={photo.filename || `Photo ${idx + 1}`}
            >
              <img
                src={resolveUrl(thumbUrl)}
                alt=""
                className="w-full h-full object-cover"
                loading="lazy"
                draggable={false}
              />
              {(photo.type === 'video' || photo.file_type === 'video') && (
                <div className="absolute inset-0 flex items-center justify-center pointer-events-none">
                  <Play size={10} fill="white" className="text-white/80" />
                </div>
              )}
            </button>
          );
        })}
        {end < photos.length && (
          <div aria-hidden className="shrink-0" style={{ width: (photos.length - end) * ITEM_STEP_PX }} />
        )}
      </div>
    </div>
  );
};
