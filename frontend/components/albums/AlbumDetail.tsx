import React, { useRef, useCallback, useEffect, useState } from 'react';
import { ArrowLeft, CheckSquare, Share2, Sparkles, Loader2 } from 'lucide-react';
import { Album, SmartAlbum, Photo } from '../../types';
import { PhotoGrid } from '../PhotoGrid';
import { useTelemetry } from '../../hooks/useTelemetry';
import { fetchEventStory, generateEventStory } from '../../services/stories';

interface AlbumDetailProps {
  album: Album | SmartAlbum;
  photos: Photo[];
  isLoading: boolean;
  onPhotoClick: (photo: Photo) => void;
  onBack: () => void;
  selectedIds: Set<string>;
  onToggleSelection: (id: string) => void;
  onToggleGroupSelection: (ids: string[]) => void;
  onShareAlbum?: (album: Album | SmartAlbum) => void;
}

/**
 * AlbumDetail - Renders album detail.
 */
export const AlbumDetail: React.FC<AlbumDetailProps> = ({ 
  album, 
  photos, 
  isLoading, 
  onPhotoClick, 
  onBack,
  selectedIds,
  onToggleSelection,
  onToggleGroupSelection,
  onShareAlbum,
}) => {
  const { logAction } = useTelemetry();
  const albumScrollRef = useRef<HTMLDivElement>(null);
  const eventId = album.type === 'smart' ? (album as SmartAlbum).event_id : undefined;
  const [story, setStory] = useState<string | null>(null);
  const [storyLoading, setStoryLoading] = useState(false);
  const [storyError, setStoryError] = useState<string | null>(null);

  // Load a previously generated recap when the event album opens.
  useEffect(() => {
    setStory(null);
    setStoryError(null);
    if (eventId == null) return;
    let cancelled = false;
    fetchEventStory(eventId)
      .then((res) => {
        if (!cancelled && res?.story) setStory(res.story);
      })
      .catch(() => {
        // No recap yet, or the server could not be reached — the button still works.
      });
    return () => {
      cancelled = true;
    };
  }, [eventId]);

  const handleGenerateStory = useCallback(async () => {
    if (eventId == null) return;
    logAction('AlbumDetail', 'generate_story', { albumId: album.id, eventId });
    setStoryLoading(true);
    setStoryError(null);
    try {
      const res = await generateEventStory(eventId);
      setStory(res.story);
    } catch (e) {
      const message = e instanceof Error ? e.message : 'Could not generate a story.';
      setStoryError(
        message.toLowerCase().includes('llm model')
          ? message
          : `Could not generate a story: ${message}`
      );
    } finally {
      setStoryLoading(false);
    }
  }, [album.id, eventId, logAction]);

  /**
   * allSelected - Performs all selected.
   */
  const allSelected = photos.length > 0 && photos.every(p => selectedIds.has(String(p.id)));

  /**
   * handleSelectAll - Handles select all.
   */
  const handleSelectAll = useCallback(() => {
    if (allSelected) {
      onToggleGroupSelection(photos.map(p => String(p.id)));
    } else {
      const idsToSelect = photos
        .filter(p => !selectedIds.has(String(p.id)))
        .map(p => String(p.id));
      if (idsToSelect.length > 0) {
        onToggleGroupSelection(idsToSelect);
      }
    }
  }, [photos, selectedIds, allSelected, onToggleGroupSelection]);

  const locationLabel = album.type === 'smart' && album.smart_type === 'places'
    ? [album.metadata?.city, album.metadata?.state, album.metadata?.country].filter(Boolean).join(', ')
    : '';

  return (
    <div className="flex flex-col h-full overflow-hidden bg-[#151312]">
      <div className="flex items-center gap-4 py-4 px-6 sm:px-8 shrink-0 bg-[#151312]/90 backdrop-blur-md border-b border-white/[0.08] sticky top-0 z-20">
        <button 
          onClick={() => { logAction('AlbumDetail', 'back', { albumId: album.id, albumName: album.name }); onBack(); }}
          className="w-8 h-8 rounded-full flex items-center justify-center text-[#a8a29e] hover:text-[#f5f5f4] bg-[#1d1b1a] hover:bg-[#2c2928] border border-white/[0.06] transition-colors cursor-pointer"
          title="Back to Collections"
        >
          <ArrowLeft size={16} />
        </button>
        <div className="flex-1 min-w-0">
          <div className="flex items-center gap-2">
            <h2 className="font-serif text-2xl sm:text-3xl text-[#f5f5f4] tracking-tight leading-none truncate">
              {album.name}
            </h2>
            {album.type === 'smart' && (
              <span className="px-2 py-0.5 rounded-full bg-[#2c2928] text-[#c6c6c7] font-mono text-[9px] tracking-wider uppercase border border-white/[0.04]">
                Smart Hub
              </span>
            )}
          </div>
          <p className="font-sans text-xs text-[#a8a29e] mt-1">
            {photos.length} {photos.length === 1 ? 'asset' : 'assets'}
            {locationLabel ? ` · ${locationLabel}` : ''}
          </p>
        </div>
        {eventId != null && (
          <button
            onClick={() => void handleGenerateStory()}
            disabled={storyLoading}
            className="flex items-center gap-1.5 px-3.5 py-1.5 rounded-full text-xs font-medium bg-[#1d1b1a] text-[#e7e1df] hover:text-white hover:bg-[#2c2928] border border-white/[0.08] transition-colors cursor-pointer disabled:opacity-60 disabled:cursor-default"
            title="Write a short recap of this event with the local LLM"
          >
            {storyLoading ? <Loader2 size={13} className="animate-spin" /> : <Sparkles size={13} />}
            <span>{storyLoading ? 'Writing…' : story ? 'Regenerate story' : 'Generate story'}</span>
          </button>
        )}
        {onShareAlbum && (
          <button
            onClick={() => {
              logAction('AlbumDetail', 'share_album', { albumId: album.id, albumName: album.name });
              onShareAlbum(album);
            }}
            className="flex items-center gap-1.5 px-3.5 py-1.5 rounded-full text-xs font-medium bg-[#1d1b1a] text-[#e7e1df] hover:text-white hover:bg-[#2c2928] border border-white/[0.08] transition-colors cursor-pointer"
            title="Share Album"
          >
            <Share2 size={13} />
            <span>Share</span>
          </button>
        )}

        {photos.length > 0 && (
          <button
            onClick={() => { logAction('AlbumDetail', allSelected ? 'deselect_all' : 'select_all', { albumId: album.id, photoCount: photos.length }); handleSelectAll(); }}
            className={`flex items-center gap-1.5 px-3.5 py-1.5 rounded-full text-xs font-medium transition-colors cursor-pointer ${
              allSelected
                ? 'bg-[#e7e1df] text-[#151312] shadow-sm font-semibold'
                : 'bg-[#1d1b1a] text-[#a8a29e] hover:text-[#f5f5f4] hover:bg-[#2c2928] border border-white/[0.08]'
            }`}
          >
            <CheckSquare size={13} />
            <span>{allSelected ? 'Deselect All' : 'Select All'}</span>
          </button>
        )}
      </div>
      <div ref={albumScrollRef} className="flex-1 overflow-y-auto px-4 sm:px-8 pb-8">
        {(story || storyError) && (
          <div
            className={`mt-5 mb-5 rounded-2xl border px-5 py-4 ${
              storyError
                ? 'border-amber-400/25 bg-amber-500/[0.08] text-amber-100'
                : 'border-white/[0.08] bg-[#1d1b1a] text-[#e7e1df]'
            }`}
            role="status"
            aria-live="polite"
          >
            <div className="flex items-center gap-1.5 mb-1.5 font-mono text-[10px] uppercase tracking-widest text-[#a8a29e]">
              <Sparkles size={11} />
              <span>Story</span>
            </div>
            <p className="font-serif text-base leading-relaxed">
              {storyError ?? story}
            </p>
          </div>
        )}
        {isLoading ? (
          <div className="flex items-center justify-center h-64">
            <div className="w-8 h-8 border-2 border-primary/20 border-t-primary rounded-full animate-spin" />
          </div>
        ) : (
          <PhotoGrid 
            photos={photos} 
            compact
            onPhotoClick={onPhotoClick} 
            selectedIds={selectedIds} 
            onToggleSelection={onToggleSelection} 
            onToggleGroupSelection={onToggleGroupSelection} 
            scrollParentRef={albumScrollRef} 
          />
        )}
      </div>
    </div>
  );
};
