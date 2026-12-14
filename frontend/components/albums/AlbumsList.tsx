import React, { useRef, useState, useEffect } from 'react';
import { 
  ChevronLeft, ChevronRight, MapPin, Tv, FileText, 
  Maximize2, Star, FolderOpen, Wallpaper, Film, Clock,
  Edit2, Download, Share2, Trash2,
  PawPrint, UtensilsCrossed, Smile, Mountain, Plane, CalendarDays
} from 'lucide-react';
import { Album, SmartAlbum } from '../../types';
import { resolveUrl } from '../../constants';
import { AlbumCard } from './AlbumCard';

interface AlbumsListProps {
  albums: (Album | SmartAlbum)[];
  onAlbumClick: (album: Album | SmartAlbum) => void;
  onRenameAlbum: (album: Album) => void;
  onDeleteAlbum: (album: Album) => void;
  onCreateAlbum: () => void;
  searchQuery?: string;
  sortBy?: 'Date Created' | 'Album Name' | 'Asset Count' | 'Recent Activity';
  viewMode?: 'comfortable' | 'compact' | 'detailed';
}

/**
 * AlbumsList - Prism smart & system albums carousel + custom collections grid.
 */
export const AlbumsList: React.FC<AlbumsListProps> = ({ 
  albums, 
  onAlbumClick, 
  onRenameAlbum,
  onDeleteAlbum,
  onCreateAlbum,
  searchQuery = '',
  sortBy = 'Date Created',
  viewMode = 'comfortable',
}) => {
  const carouselRef = useRef<HTMLDivElement>(null);
  const [menuAnchor, setMenuAnchor] = useState<{
    x: number;
    y: number;
    album: Album | SmartAlbum;
  } | null>(null);

  // Close context menu on outside click
  useEffect(() => {
    const handleOutsideClick = () => setMenuAnchor(null);
    window.addEventListener('click', handleOutsideClick);
    return () => window.removeEventListener('click', handleOutsideClick);
  }, []);

  const handleScroll = (offset: number) => {
    if (carouselRef.current) {
      carouselRef.current.scrollBy({ left: offset, behavior: 'smooth' });
    }
  };

  // Smart albums are computed live by the backend from the photo library.
  const allSmart = albums.filter((a): a is SmartAlbum => a.type === 'smart');
  const smartAlbums = allSmart.filter((a) => a.category !== 'event');
  const eventAlbums = allSmart.filter((a) => a.category === 'event');
  const customAlbums = albums.filter((a): a is Album => a.type !== 'smart');

  // Filter custom albums by search query
  const filteredCustomAlbums = customAlbums.filter(album => {
    return !searchQuery || album.name.toLowerCase().includes(searchQuery.toLowerCase());
  });

  // Sort filtered custom albums
  const sortedCustomAlbums = [...filteredCustomAlbums].sort((a, b) => {
    if (sortBy === 'Album Name') {
      return a.name.localeCompare(b.name);
    }
    if (sortBy === 'Asset Count') {
      return (b.photo_count || 0) - (a.photo_count || 0);
    }
    if (sortBy === 'Date Created' || sortBy === 'Recent Activity') {
      const dateA = a.created_at ? new Date(a.created_at).getTime() : 0;
      const dateB = b.created_at ? new Date(b.created_at).getTime() : 0;
      return dateB - dateA;
    }
    return 0;
  });

  const renderSmartIcon = (smartType: string) => {
    switch (smartType) {
      case 'places':
        return <MapPin size={16} className="text-[#e7e1df]" />;
      case 'screenshots':
        return <Tv size={16} className="text-[#e7e1df]" />;
      case 'documents':
        return <FileText size={16} className="text-[#e7e1df]" />;
      case 'panoramas':
        return <Maximize2 size={16} className="text-[#e7e1df]" />;
      case 'videos':
        return <Film size={16} className="text-[#e7e1df]" />;
      case 'recent':
        return <Clock size={16} className="text-[#e7e1df]" />;
      case 'favorites':
        return <Star size={16} className="text-amber-300 fill-amber-300" />;
      case 'pets':
        return <PawPrint size={16} className="text-[#e7e1df]" />;
      case 'food':
        return <UtensilsCrossed size={16} className="text-[#e7e1df]" />;
      case 'selfies':
        return <Smile size={16} className="text-[#e7e1df]" />;
      case 'nature':
        return <Mountain size={16} className="text-[#e7e1df]" />;
      default:
        return <FolderOpen size={16} className="text-[#e7e1df]" />;
    }
  };

  const handleOpenMenu = (album: Album | SmartAlbum, e: React.MouseEvent) => {
    e.stopPropagation();
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    setMenuAnchor({
      x: Math.min(rect.left, window.innerWidth - 220),
      y: rect.bottom + 6,
      album,
    });
  };

  return (
    <div className="flex flex-col w-full pb-16">
      {/* ── SECTION 1: SMART & SYSTEM ALBUMS (live from backend) ── */}
      {smartAlbums.length > 0 && (
        <section className="flex flex-col gap-3 mb-10">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2.5">
              <h2 className="text-[11px] font-mono uppercase tracking-widest text-[#a8a29e]">
                Smart &amp; System Albums
              </h2>
              <span className="px-2.5 py-0.5 rounded-full bg-[#2c2928] text-[#c6c6c7] font-mono text-[10px] tracking-wider uppercase border border-white/[0.04]">
                Auto-Indexed
              </span>
            </div>
            <div className="flex items-center gap-1.5">
              <button
                type="button"
                onClick={() => handleScroll(-260)}
                className="w-7 h-7 rounded-full flex items-center justify-center text-[#a8a29e] hover:text-[#f5f5f4] bg-[#1d1b1a] hover:bg-[#2c2928] border border-white/[0.06] transition-colors cursor-pointer shadow-sm"
                title="Scroll left"
              >
                <ChevronLeft size={16} />
              </button>
              <button
                type="button"
                onClick={() => handleScroll(260)}
                className="w-7 h-7 rounded-full flex items-center justify-center text-[#a8a29e] hover:text-[#f5f5f4] bg-[#1d1b1a] hover:bg-[#2c2928] border border-white/[0.06] transition-colors cursor-pointer shadow-sm"
                title="Scroll right"
              >
                <ChevronRight size={16} />
              </button>
            </div>
          </div>

          {/* Horizontal Snap Scroll Carousel */}
          <div 
            ref={carouselRef}
            className="flex gap-4 overflow-x-auto pb-2 scrollbar-none snap-x snap-mandatory"
            style={{ scrollbarWidth: 'none', msOverflowStyle: 'none' }}
          >
            {smartAlbums.map((album) => (
              <article 
                key={String(album.id)}
                onClick={() => onAlbumClick(album)}
                className="snap-start flex-shrink-0 w-64 group cursor-pointer select-none"
              >
                <div className="relative h-36 rounded-2xl bg-[#1d1b1a] overflow-hidden shadow-md border border-white/[0.05]">
                  {album.cover_url ? (
                    <img 
                      src={resolveUrl(album.cover_url)} 
                      alt={album.name}
                      className="w-full h-full object-cover group-hover:scale-105 transition-transform duration-500 ease-out brightness-[0.78] group-hover:brightness-95"
                      loading="lazy"
                    />
                  ) : (
                    <div className="w-full h-full flex items-center justify-center bg-gradient-to-br from-[#211f1e] to-[#151312]">
                      {renderSmartIcon(album.smart_type)}
                    </div>
                  )}
                  <div className="absolute inset-0 bg-gradient-to-t from-[#100e0d] via-[#100e0d]/30 to-transparent" />
                  
                  {/* Floating Icon Badge */}
                  <div className="absolute top-2.5 left-2.5 w-7 h-7 rounded-full bg-[#151312]/80 backdrop-blur-md flex items-center justify-center border border-white/[0.08] shadow-sm">
                    {renderSmartIcon(album.smart_type)}
                  </div>

                  {/* Bottom Labeling */}
                  <div className="absolute bottom-2.5 left-3 right-3 flex flex-col">
                    <h3 className="font-serif text-[1.125rem] leading-tight text-[#f5f5f4] group-hover:text-white transition-colors truncate">
                      {album.name}
                    </h3>
                    <p className="font-sans text-[0.75rem] text-[#a8a29e] mt-0.5 truncate">
                      {album.photo_count.toLocaleString()} {album.photo_count === 1 ? 'item' : 'items'}
                    </p>
                  </div>
                </div>
              </article>
            ))}
          </div>
        </section>
      )}

      {/* ── SECTION 1b: TRIPS & EVENTS (grouped automatically by date) ── */}
      {eventAlbums.length > 0 && (
        <section className="flex flex-col gap-3 mb-10" aria-label="Trips and events">
          <div className="flex items-center gap-2.5">
            <h2 className="text-[11px] font-mono uppercase tracking-widest text-[#a8a29e]">
              Trips &amp; Events
            </h2>
            <span className="text-[11px] text-[#78716c]">
              {eventAlbums.length} found automatically
            </span>
          </div>
          <div className="grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-4 xl:grid-cols-5 gap-4">
            {eventAlbums.map((album) => {
              const isTrip = album.event_type === 'trip';
              const Icon = isTrip ? Plane : CalendarDays;
              return (
                <button
                  key={String(album.id)}
                  type="button"
                  onClick={() => onAlbumClick(album)}
                  className="group text-left cursor-pointer select-none"
                >
                  <div className="relative aspect-[4/3] rounded-2xl bg-[#1d1b1a] overflow-hidden shadow-md border border-white/[0.05]">
                    {album.cover_url ? (
                      <img
                        src={resolveUrl(album.cover_url)}
                        alt=""
                        className="w-full h-full object-cover group-hover:scale-105 transition-transform duration-500 ease-out brightness-[0.85] group-hover:brightness-100"
                        loading="lazy"
                      />
                    ) : (
                      <div className="w-full h-full flex items-center justify-center">
                        <Icon size={22} className="text-[#a8a29e]" />
                      </div>
                    )}
                    <div className="absolute top-2.5 left-2.5 flex items-center gap-1 px-2 py-0.5 rounded-full bg-[#151312]/80 backdrop-blur-md border border-white/[0.08] text-[10px] text-[#e7e1df]">
                      <Icon size={11} />
                      {isTrip ? 'Trip' : 'Day out'}
                    </div>
                  </div>
                  <h3 className="mt-2 text-sm text-[#f5f5f4] group-hover:text-white truncate">{album.name}</h3>
                  <p className="text-xs text-[#a8a29e]">
                    {album.photo_count.toLocaleString()} {album.photo_count === 1 ? 'item' : 'items'}
                  </p>
                </button>
              );
            })}
          </div>
        </section>
      )}

      {/* ── SECTION 2: CUSTOM COLLECTIONS ── */}
      <section className="flex flex-col gap-6">
        {/* Header */}
        <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-4">
          <div className="flex items-center gap-3">
            <h2 className="font-serif text-2xl sm:text-3xl text-[#f5f5f4] tracking-tight">
              Custom Collections
            </h2>
            <span className="px-2.5 py-0.5 rounded-full bg-[#211f1e] border border-white/[0.08] text-[#a8a29e] font-mono text-[11px]">
              {sortedCustomAlbums.length} {sortedCustomAlbums.length === 1 ? 'Album' : 'Albums'}
            </span>
          </div>
        </div>

        {/* Multi-column Grid based on View Mode */}
        {sortedCustomAlbums.length === 0 ? (
          <div className="py-20 flex flex-col items-center justify-center text-center rounded-2xl bg-[#1d1b1a]/40 border border-white/[0.04] p-8">
            <div className="w-14 h-14 rounded-2xl bg-[#211f1e] flex items-center justify-center text-[#78716c] mb-3 border border-white/[0.06]">
              <FolderOpen size={28} />
            </div>
            <h3 className="font-serif text-lg text-[#f5f5f4] mb-1">No collections found</h3>
            <p className="text-xs text-[#a8a29e] max-w-sm mb-4">
              {searchQuery ? `No albums matching "${searchQuery}".` : 'Create your first custom collection to organize master plates.'}
            </p>
            <button
              type="button"
              onClick={onCreateAlbum}
              className="px-4 py-2 rounded-full bg-[#e7e1df] text-[#151312] hover:bg-white text-xs font-medium transition-all shadow-sm cursor-pointer"
            >
              + Create New Collection
            </button>
          </div>
        ) : (
          <div 
            className={
              viewMode === 'compact'
                ? 'grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-6 gap-3.5 transition-all duration-300'
                : viewMode === 'detailed'
                ? 'grid grid-cols-1 sm:grid-cols-2 gap-6 transition-all duration-300'
                : 'grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-6 transition-all duration-300'
            }
          >
            {sortedCustomAlbums.map((album) => (
              <AlbumCard
                key={album.id}
                album={album}
                onClick={onAlbumClick}
                onRename={onRenameAlbum}
                onDelete={onDeleteAlbum}
                onOpenMenu={handleOpenMenu}
                viewMode={viewMode}
              />
            ))}
          </div>
        )}
      </section>

      {/* ── Context Menu Floating Element ── */}
      {menuAnchor && (
        <div 
          className="fixed z-50 w-52 rounded-xl bg-[#211f1e] border border-white/[0.12] shadow-2xl p-1.5 flex flex-col gap-0.5 animate-in fade-in zoom-in-95 duration-100"
          style={{ top: `${menuAnchor.y}px`, left: `${menuAnchor.x}px` }}
          onClick={(e) => e.stopPropagation()}
        >
          <button 
            type="button"
            onClick={() => {
              alert(`Cover photo updated for "${menuAnchor.album.name}".`);
              setMenuAnchor(null);
            }}
            className="flex items-center gap-2.5 px-3 py-2 text-left rounded-lg text-xs font-medium text-[#e7e1df] hover:bg-[#2c2928] hover:text-white transition-colors cursor-pointer"
          >
            <Wallpaper size={15} className="text-[#a8a29e]" />
            <span>Set Cover Photo</span>
          </button>

          <button 
            type="button"
            onClick={() => {
              if (menuAnchor.album.type !== 'smart') {
                onRenameAlbum(menuAnchor.album as Album);
              }
              setMenuAnchor(null);
            }}
            className="flex items-center gap-2.5 px-3 py-2 text-left rounded-lg text-xs font-medium text-[#e7e1df] hover:bg-[#2c2928] hover:text-white transition-colors cursor-pointer"
          >
            <Edit2 size={15} className="text-[#a8a29e]" />
            <span>Rename Album</span>
          </button>

          <button 
            type="button"
            onClick={() => {
              alert(`Batch export initialized for "${menuAnchor.album.name}".`);
              setMenuAnchor(null);
            }}
            className="flex items-center gap-2.5 px-3 py-2 text-left rounded-lg text-xs font-medium text-[#e7e1df] hover:bg-[#2c2928] hover:text-white transition-colors cursor-pointer"
          >
            <Download size={15} className="text-[#a8a29e]" />
            <span>Batch Export...</span>
          </button>

          <button 
            type="button"
            onClick={() => {
              if (navigator.clipboard) {
                navigator.clipboard.writeText(`prism://album/${menuAnchor.album.id}`);
                alert(`Vault link copied to clipboard: prism://album/${menuAnchor.album.id}`);
              }
              setMenuAnchor(null);
            }}
            className="flex items-center gap-2.5 px-3 py-2 text-left rounded-lg text-xs font-medium text-[#e7e1df] hover:bg-[#2c2928] hover:text-white transition-colors cursor-pointer"
          >
            <Share2 size={15} className="text-[#a8a29e]" />
            <span>Share Vault Link</span>
          </button>

          <div className="h-[1px] bg-white/[0.08] my-1" />

          <button 
            type="button"
            onClick={() => {
              if (menuAnchor.album.type !== 'smart') {
                onDeleteAlbum(menuAnchor.album as Album);
              }
              setMenuAnchor(null);
            }}
            className="flex items-center gap-2.5 px-3 py-2 text-left rounded-lg text-xs font-medium text-rose-400 hover:bg-rose-500/15 hover:text-rose-300 transition-colors cursor-pointer"
          >
            <Trash2 size={15} />
            <span>Delete Album</span>
          </button>
        </div>
      )}
    </div>
  );
};

