import type { StateCreator } from 'zustand';
import type { ClipboardItem, NLEStore } from './types';
import { BOOKMARK_COLORS, type Bookmark, type SelectedItem } from '@/types/nle';
import { nextBookmarkId } from './helpers';

export interface UISlice {
  zoomLevel: number;
  scrollOffset: number;
  selectedItem: SelectedItem | null;
  isExportDialogOpen: boolean;
  snapEnabled: boolean;
  bookmarks: Bookmark[];
  clipboardItem: ClipboardItem | null;

  setExportDialogOpen: (open: boolean) => void;
  setZoomLevel: (level: number) => void;
  setScrollOffset: (offset: number) => void;
  toggleSnap: () => void;
  setClipboardItem: (item: ClipboardItem | null) => void;
  addBookmark: (label?: string, color?: string) => void;
  removeBookmark: (bookmarkId: string) => void;
  updateBookmark: (bookmarkId: string, updates: Partial<Bookmark>) => void;
}

/**
 * createUISlice - Creates the UI, viewport, bookmark, and clipboard state slice.
 */
export const createUISlice: StateCreator<NLEStore, [], [], UISlice> = (set, get) => ({
  zoomLevel: 100,
  scrollOffset: 0,
  selectedItem: null,
  isExportDialogOpen: false,
  snapEnabled: true,
  bookmarks: [],
  clipboardItem: null,

  setExportDialogOpen: (open) => set({ isExportDialogOpen: open }),
  setZoomLevel: (level) => set({ zoomLevel: Math.max(10, Math.min(500, level)) }),
  setScrollOffset: (offset) => set({ scrollOffset: Math.max(0, offset) }),
  toggleSnap: () => set((s) => ({ snapEnabled: !s.snapEnabled })),
  setClipboardItem: (item) => set({ clipboardItem: item }),

  addBookmark: (label, color) => {
    const { playheadPosition, bookmarks } = get();
    const bookmark: Bookmark = {
      id: nextBookmarkId(),
      time: playheadPosition,
      label: label ?? `Marker ${bookmarks.length + 1}`,
      color: color ?? BOOKMARK_COLORS[0],
    };
    set({ bookmarks: [...bookmarks, bookmark], isDirty: true });
  },

  removeBookmark: (bookmarkId) => {
    set((s) => ({
      bookmarks: s.bookmarks.filter((b) => b.id !== bookmarkId),
      isDirty: true,
    }));
  },

  updateBookmark: (bookmarkId, updates) => {
    set((s) => ({
      bookmarks: s.bookmarks.map((b) =>
        b.id === bookmarkId ? { ...b, ...updates } : b
      ),
      isDirty: true,
    }));
  },
});
