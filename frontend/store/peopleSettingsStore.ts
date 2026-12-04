import { create } from 'zustand';
import { API_BASE } from '../constants';

export type PeopleCardStyle = 'classic' | 'polaroid' | 'avatar';
export type PeopleDensity = 'compact' | 'cozy' | 'comfortable';
export type PeopleDefaultSort = 'most_photos' | 'name_asc' | 'recently_added';
export type AutoCoverMode = 'most_recent' | 'highest_confidence' | 'sharpest';

export interface HiddenPersonEntry {
  id: string;
  name: string;
  thumbnail?: string | null;
}

const STORAGE_KEY = 'prism_people_settings';

interface PeopleDisplaySettings {
  minFaces: number;
  cardStyle: PeopleCardStyle;
  density: PeopleDensity;
  hideUnnamed: boolean;
  showCounts: boolean;
  defaultSort: PeopleDefaultSort;
  showFaceBoxesInLightbox: boolean;
  hiddenPeople: HiddenPersonEntry[];
}

interface PeopleSettingsState extends PeopleDisplaySettings {
  matchThreshold: number;
  minFaceConfidence: number;
  minFaceSizePx: number;
  autoCoverMode: AutoCoverMode;
  isSavingThreshold: boolean;
  thresholdSaveError: string | null;
  setMinFaces: (value: number) => void;
  setCardStyle: (value: PeopleCardStyle) => void;
  setDensity: (value: PeopleDensity) => void;
  setHideUnnamed: (value: boolean) => void;
  setShowCounts: (value: boolean) => void;
  setDefaultSort: (value: PeopleDefaultSort) => void;
  setShowFaceBoxesInLightbox: (value: boolean) => void;
  hidePerson: (person: HiddenPersonEntry) => void;
  unhidePerson: (id: string) => void;
  unhideAllPeople: () => void;
  /** Local slider move — persisted to the backend by commitPeopleSettings. */
  setMatchThreshold: (value: number) => void;
  setMinFaceConfidence: (value: number) => void;
  setMinFaceSizePx: (value: number) => void;
  setAutoCoverMode: (value: AutoCoverMode) => void;
  commitMatchThreshold: () => Promise<void>;
  commitPeopleSettings: () => Promise<void>;
  fetchMatchThreshold: () => Promise<void>;
}

/**
 * loadDisplaySettings - Reads the locally persisted People display settings.
 */
function loadDisplaySettings(): PeopleDisplaySettings {
  const defaults: PeopleDisplaySettings = {
    minFaces: 1,
    cardStyle: 'classic',
    density: 'cozy',
    hideUnnamed: false,
    showCounts: true,
    defaultSort: 'most_photos',
    showFaceBoxesInLightbox: false,
    hiddenPeople: [],
  };
  if (typeof window === 'undefined') return defaults;
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return defaults;
    const parsed = JSON.parse(raw);
    if (parsed.cardStyle === 'spotlight') {
      parsed.cardStyle = 'avatar';
    }
    return { ...defaults, ...parsed };
  } catch {
    return defaults;
  }
}

/**
 * saveDisplaySettings - Persists the locally stored People display settings.
 */
function saveDisplaySettings(values: PeopleDisplaySettings) {
  if (typeof window === 'undefined') return;
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(values));
  } catch (e) {
    console.warn('[peopleSettingsStore] save failed:', e);
  }
}

/**
 * displayOf - Picks only the locally persisted keys out of the full state.
 */
function displayOf(state: PeopleDisplaySettings): PeopleDisplaySettings {
  return {
    minFaces: state.minFaces,
    cardStyle: state.cardStyle,
    density: state.density,
    hideUnnamed: state.hideUnnamed,
    showCounts: state.showCounts,
    defaultSort: state.defaultSort,
    showFaceBoxesInLightbox: state.showFaceBoxesInLightbox,
    hiddenPeople: state.hiddenPeople,
  };
}

/**
 * usePeopleSettingsStore - Hook managing People tab display settings (local)
 * and clustering/detection settings (persisted in the backend settings table).
 */
export const usePeopleSettingsStore = create<PeopleSettingsState>((set, get) => ({
  ...loadDisplaySettings(),

  matchThreshold: 0.45,
  minFaceConfidence: 0.5,
  minFaceSizePx: 40,
  autoCoverMode: 'most_recent',
  isSavingThreshold: false,
  thresholdSaveError: null,

  setMinFaces: (value) => {
    set({ minFaces: Math.max(1, Math.round(value)) });
    saveDisplaySettings(displayOf(get()));
  },
  setCardStyle: (value) => {
    set({ cardStyle: value });
    saveDisplaySettings(displayOf(get()));
  },
  setDensity: (value) => {
    set({ density: value });
    saveDisplaySettings(displayOf(get()));
  },
  setHideUnnamed: (value) => {
    set({ hideUnnamed: value });
    saveDisplaySettings(displayOf(get()));
  },
  setShowCounts: (value) => {
    set({ showCounts: value });
    saveDisplaySettings(displayOf(get()));
  },
  setDefaultSort: (value) => {
    set({ defaultSort: value });
    saveDisplaySettings(displayOf(get()));
  },
  setShowFaceBoxesInLightbox: (value) => {
    set({ showFaceBoxesInLightbox: value });
    saveDisplaySettings(displayOf(get()));
  },
  hidePerson: (person) => {
    const existing = get().hiddenPeople;
    if (existing.some((p) => p.id === person.id)) return;
    set({ hiddenPeople: [...existing, person] });
    saveDisplaySettings(displayOf(get()));
  },
  unhidePerson: (id) => {
    set({ hiddenPeople: get().hiddenPeople.filter((p) => p.id !== id) });
    saveDisplaySettings(displayOf(get()));
  },
  unhideAllPeople: () => {
    set({ hiddenPeople: [] });
    saveDisplaySettings(displayOf(get()));
  },

  setMatchThreshold: (value) => set({ matchThreshold: value, thresholdSaveError: null }),
  setMinFaceConfidence: (value) => set({ minFaceConfidence: value, thresholdSaveError: null }),
  setMinFaceSizePx: (value) => set({ minFaceSizePx: value, thresholdSaveError: null }),
  setAutoCoverMode: (value) => {
    set({ autoCoverMode: value, thresholdSaveError: null });
    void get().commitPeopleSettings();
  },

  commitPeopleSettings: async () => {
    const { matchThreshold, minFaceConfidence, minFaceSizePx, autoCoverMode } = get();
    set({ isSavingThreshold: true, thresholdSaveError: null });
    try {
      const res = await fetch(`${API_BASE}/api/v1/people/settings`, {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          match_threshold: matchThreshold,
          min_face_confidence: minFaceConfidence,
          min_face_size_px: minFaceSizePx,
          auto_cover_mode: autoCoverMode,
        }),
      });
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const data = await res.json();
      set({
        matchThreshold:
          typeof data.match_threshold === 'number' ? data.match_threshold : matchThreshold,
        minFaceConfidence:
          typeof data.min_face_confidence === 'number'
            ? data.min_face_confidence
            : minFaceConfidence,
        minFaceSizePx:
          typeof data.min_face_size_px === 'number' ? data.min_face_size_px : minFaceSizePx,
        autoCoverMode:
          data.auto_cover_mode === 'highest_confidence' ||
          data.auto_cover_mode === 'sharpest' ||
          data.auto_cover_mode === 'most_recent'
            ? data.auto_cover_mode
            : autoCoverMode,
        isSavingThreshold: false,
      });
    } catch (e) {
      console.error('Failed to save people settings:', e);
      set({
        isSavingThreshold: false,
        thresholdSaveError: 'Failed to save people settings',
      });
    }
  },

  commitMatchThreshold: async () => {
    await get().commitPeopleSettings();
  },

  fetchMatchThreshold: async () => {
    try {
      const res = await fetch(`${API_BASE}/api/v1/people/settings`);
      if (!res.ok) return;
      const data = await res.json();
      set({
        ...(typeof data.match_threshold === 'number'
          ? { matchThreshold: data.match_threshold }
          : {}),
        ...(typeof data.min_face_confidence === 'number'
          ? { minFaceConfidence: data.min_face_confidence }
          : {}),
        ...(typeof data.min_face_size_px === 'number'
          ? { minFaceSizePx: data.min_face_size_px }
          : {}),
        ...(data.auto_cover_mode === 'highest_confidence' ||
        data.auto_cover_mode === 'sharpest' ||
        data.auto_cover_mode === 'most_recent'
          ? { autoCoverMode: data.auto_cover_mode }
          : {}),
      });
    } catch (e) {
      console.error('Failed to fetch people settings:', e);
    }
  },
}));
