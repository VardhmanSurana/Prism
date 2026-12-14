import type { Dispatch, SetStateAction, RefObject } from 'react';
import { Photo } from '../../types';
import { SearchFilters, ViewMode } from '../../types';
import type { GalleryLayoutMode } from '@/store/galleryLayoutStore';

export interface ImportProgressStatus {
  is_scanning: boolean;
  total_files: number;
  processed_files: number;
  progress: number;
}

export interface PhotoGridProps {
  photos: Photo[];
  isLoading?: boolean;
  currentView?: ViewMode;
  compact?: boolean;
  onPhotoClick: (photo: Photo) => void;
  selectedIds: Set<string>;
  onToggleSelection: (id: string) => void;
  onToggleGroupSelection: (ids: string[]) => void;
  scrollParentRef?: RefObject<HTMLDivElement | null>;
  onSearch?: (filters: SearchFilters | null) => void;
  activeQuery?: string;
  onUpdatePhotos?: Dispatch<SetStateAction<Photo[]>>;
  onBulkFavorite?: (selectedIds: Set<string>) => Promise<void>;
  onBulkDelete?: (selectedIds: Set<string>) => Promise<void>;
  onBulkLockToggle?: (selectedIds: Set<string>) => Promise<void>;
  onFavoriteToggle?: (id: string | number, current: boolean) => Promise<void>;
  layoutMode?: GalleryLayoutMode;
  onLayoutModeChange?: (mode: GalleryLayoutMode) => void;
  onMonographClick?: () => void;
}

export interface PhotoGridHeaderProps {
  dateKey: string;
  photoIds: string[];
  location?: string;
  selectedIds?: Set<string>;
  onToggleGroupSelection?: (ids: string[]) => void;
  virtualRowStart: number;
  virtualRowKey: React.Key;
  virtualRowIndex: number;
  measureElement: (element: HTMLElement | null) => void;
  isHovered?: boolean;
  sectionCount?: number;
}

export interface PhotoItemProps {
  photo: Photo;
  isSelected: boolean;
  isSelectionMode: boolean;
  isFullRow: boolean;
  rowHeight: number;
  rowPadding: number;
  onPhotoClick: (photo: Photo) => void;
  onToggleSelection: (id: string) => void;
  isRowHovered: boolean;
  isFocused?: boolean;
  onFocus?: () => void;
  isEditorialHero?: boolean;
  layoutMode?: GalleryLayoutMode;
  onFavoriteToggle?: (id: string | number, current: boolean) => Promise<void>;
}

export interface PhotoGridRowProps {
  photos: Photo[];
  isFull: boolean;
  selectedIds: Set<string>;
  isSelectionMode: boolean;
  rowHeight: number;
  rowPadding: number;
  onPhotoClick: (photo: Photo) => void;
  onToggleSelection: (id: string) => void;
  virtualRowStart: number;
  virtualRowKey: React.Key;
  virtualRowIndex: number;
  measureElement: (element: HTMLElement | null) => void;
  dateKey: string;
  isRowHovered: boolean;
  onRowHover: (dateKey: string | null) => void;
  focusedPhotoId?: string | null;
  onPhotoFocus?: (id: string) => void;
  heroPhotoId?: string | number | null;
  layoutMode?: GalleryLayoutMode;
  onFavoriteToggle?: (id: string | number, current: boolean) => Promise<void>;
}


export type RowItem =
  | { type: 'header'; dateKey: string; photoIds: string[]; location?: string }
  | { type: 'row'; photos: Photo[]; isFull: boolean; heroPhotoId?: string | number };

export type VirtualRowItem =
  | RowItem
  | { type: 'empty' }
  | { type: 'list-item'; photo: Photo };
