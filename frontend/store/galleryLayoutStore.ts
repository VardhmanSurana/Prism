import { create } from 'zustand';

const STORAGE_KEY = 'prism_gallery_layout';
const STORAGE_VERSION = 2;
/** Legacy Appearance key; density now lives only in this store. */
const LEGACY_DENSITY_KEY = 'prism_density';

export type RowHeight = 'compact' | 'default' | 'spacious';
export type PhotoDensity = 'relaxed' | 'default' | 'compact';
// ponytail: standardized on signature Prism Dark Glass theme
export type GalleryStyle = 'prism';
export type ImageGrouping = 'none' | 'months' | 'years';
export type GalleryLayoutMode = 'editorial' | 'grid' | 'dense' | 'list';

export interface GalleryLayoutSettings {
  version: number;
  rowHeight: RowHeight;
  photoDensity: PhotoDensity;
  galleryStyle: GalleryStyle;
  imageGrouping: ImageGrouping;
  cornerRadius: number; // 0-32px, 0 = sharp
  layoutMode: GalleryLayoutMode;
}

const ROW_HEIGHT_MAP: Record<RowHeight, number> = {
  compact: 200,
  default: 280,
  spacious: 360,
};

const DENSITY_MAP: Record<PhotoDensity, number> = {
  relaxed: 3,
  default: 4,
  compact: 5,
};

const LEGACY_DENSITY_MAP: Record<string, PhotoDensity> = {
  compact: 'compact',
  standard: 'default',
  spacious: 'relaxed',
};

/**
 * defaultSettings - Builds a fresh settings object.
 */
function defaultSettings(): GalleryLayoutSettings {
  return {
    version: STORAGE_VERSION,
    rowHeight: 'default',
    photoDensity: 'default',
    galleryStyle: 'prism',
    imageGrouping: 'none',
    cornerRadius: 0,
    layoutMode: 'editorial',
  };
}

/**
 * readLegacyDensity - Reads the pre-store `prism_density` value, if present.
 */
function readLegacyDensity(): PhotoDensity | null {
  try {
    const stored = localStorage.getItem(LEGACY_DENSITY_KEY);
    return stored ? LEGACY_DENSITY_MAP[stored] ?? null : null;
  } catch {
    return null;
  }
}

/**
 * loadSettings - Loads persisted layout settings, migrating legacy density once.
 */
function loadSettings(): GalleryLayoutSettings {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (raw) {
      const parsed = JSON.parse(raw) as Partial<GalleryLayoutSettings>;
      if (parsed.version !== STORAGE_VERSION) {
        localStorage.removeItem(STORAGE_KEY);
        return defaultSettings();
      }
      return {
        version: STORAGE_VERSION,
        rowHeight: parsed.rowHeight && ROW_HEIGHT_MAP[parsed.rowHeight] !== undefined ? parsed.rowHeight : 'default',
        photoDensity: parsed.photoDensity && DENSITY_MAP[parsed.photoDensity] !== undefined ? parsed.photoDensity : 'default',
        galleryStyle: 'prism',
        imageGrouping: parsed.imageGrouping || 'none',
        cornerRadius: typeof parsed.cornerRadius === 'number' ? parsed.cornerRadius : 0,
        layoutMode: parsed.layoutMode || 'editorial',
      };
    }
  } catch {}

  const legacyDensity = readLegacyDensity();
  if (legacyDensity) {
    const migrated = { ...defaultSettings(), photoDensity: legacyDensity };
    try {
      saveSettings(migrated);
      localStorage.removeItem(LEGACY_DENSITY_KEY);
    } catch {
      // Storage can be unavailable in tests; the in-memory settings still apply.
    }
    return migrated;
  }

  return defaultSettings();
}

/**
 * saveSettings - Performs save settings.
 */
function saveSettings(settings: GalleryLayoutSettings) {
  localStorage.setItem(STORAGE_KEY, JSON.stringify(settings));
}

interface GalleryLayoutState {
  settings: GalleryLayoutSettings;
  rowHeightPx: number;
  maxRowWidth: number;
  galleryStyle: GalleryStyle;
  setRowHeight: (rowHeight: RowHeight) => void;
  setPhotoDensity: (photoDensity: PhotoDensity) => void;
  setGalleryStyle: (galleryStyle: GalleryStyle) => void;
  setImageGrouping: (imageGrouping: ImageGrouping) => void;
  setCornerRadius: (cornerRadius: number) => void;
  setLayoutMode: (layoutMode: GalleryLayoutMode) => void;
}

/**
 * useGalleryLayoutStore - Hook managing gallery layout store.
 */
const initialSettings = loadSettings();

export const useGalleryLayoutStore = create<GalleryLayoutState>((set) => ({
  settings: initialSettings,
  rowHeightPx: ROW_HEIGHT_MAP[initialSettings.rowHeight],
  maxRowWidth: DENSITY_MAP[initialSettings.photoDensity],
  galleryStyle: initialSettings.galleryStyle,

  setRowHeight: (rowHeight) =>
    set((state) => {
      const next = { ...state.settings, rowHeight };
      saveSettings(next);
      return {
        settings: next,
        rowHeightPx: ROW_HEIGHT_MAP[rowHeight],
      };
    }),

  setPhotoDensity: (photoDensity) =>
    set((state) => {
      const next = { ...state.settings, photoDensity };
      saveSettings(next);
      return {
        settings: next,
        maxRowWidth: DENSITY_MAP[photoDensity],
      };
    }),

  setGalleryStyle: (galleryStyle) =>
    set((state) => {
      const next = { ...state.settings, galleryStyle };
      saveSettings(next);
      return {
        settings: next,
        galleryStyle,
      };
    }),

  setImageGrouping: (imageGrouping) =>
    set((state) => {
      const next = { ...state.settings, imageGrouping };
      saveSettings(next);
      return { settings: next };
    }),

  setCornerRadius: (cornerRadius) =>
    set((state) => {
      const next = { ...state.settings, cornerRadius };
      saveSettings(next);
      return { settings: next };
    }),

  setLayoutMode: (layoutMode) =>
    set((state) => {
      const next = { ...state.settings, layoutMode };
      saveSettings(next);
      return { settings: next };
    }),
}));

/**
 * migrateLegacyDensity - Applies a late `prism_density` write (for example from
 * onboarding) and then removes the legacy key so this store stays canonical.
 */
export function migrateLegacyDensity(): void {
  const legacyDensity = readLegacyDensity();
  if (!legacyDensity) return;

  try {
    localStorage.removeItem(LEGACY_DENSITY_KEY);
  } catch {
    // Ignore storage failures; the store update below still applies.
  }

  if (useGalleryLayoutStore.getState().settings.photoDensity !== legacyDensity) {
    useGalleryLayoutStore.getState().setPhotoDensity(legacyDensity);
  }
}

/**
 * getRowHeightPx - Retrieves get row height px.
 */
export function getRowHeightPx(setting: RowHeight): number {
  return ROW_HEIGHT_MAP[setting];
}

/**
 * getMaxRowWidth - Retrieves get max row width.
 */
export function getMaxRowWidth(setting: PhotoDensity): number {
  return DENSITY_MAP[setting];
}
