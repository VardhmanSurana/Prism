export type AccentTone = 'gold' | 'gray' | 'emerald' | 'indigo';

export interface AccentDefinition {
  id: AccentTone;
  label: string;
  /** Swatch colour shown in the settings UI. */
  hex: string;
  /** Space-separated RGB channels consumed by `rgb(var(--color-primary) / <alpha>)`. */
  rgb: string;
}

export const ACCENT_STORAGE_KEY = 'prism_accent';
export const DEFAULT_ACCENT: AccentTone = 'gray';

export const ACCENT_DEFINITIONS: AccentDefinition[] = [
  { id: 'gold', label: 'Prism Amber Gold', hex: '#fbbf24', rgb: '251 191 36' },
  { id: 'gray', label: 'Luminous Gray', hex: '#ffffff', rgb: '255 255 255' },
  { id: 'emerald', label: 'Emerald Sage', hex: '#10b981', rgb: '16 185 129' },
  { id: 'indigo', label: 'Indigo Blue', hex: '#818cf8', rgb: '129 140 248' },
];

/** isAccentTone - Narrows an arbitrary stored string to a supported accent. */
export function isAccentTone(value: unknown): value is AccentTone {
  return ACCENT_DEFINITIONS.some((accent) => accent.id === value);
}

/** getAccentDefinition - Resolves a tone definition, falling back to the default. */
export function getAccentDefinition(tone: AccentTone): AccentDefinition {
  return ACCENT_DEFINITIONS.find((accent) => accent.id === tone)
    ?? ACCENT_DEFINITIONS.find((accent) => accent.id === DEFAULT_ACCENT)!;
}

/** getStoredAccent - Reads the persisted tone without trusting malformed values. */
export function getStoredAccent(): AccentTone {
  if (typeof localStorage === 'undefined') return DEFAULT_ACCENT;
  try {
    const stored = localStorage.getItem(ACCENT_STORAGE_KEY);
    return isAccentTone(stored) ? stored : DEFAULT_ACCENT;
  } catch {
    return DEFAULT_ACCENT;
  }
}

/** applyAccent - Writes the tone into the Tailwind primary colour variable. */
export function applyAccent(tone: AccentTone): void {
  if (typeof document === 'undefined') return;
  document.documentElement.style.setProperty('--color-primary', getAccentDefinition(tone).rgb);
}

/** persistAccent - Stores and immediately applies an accent tone. */
export function persistAccent(tone: AccentTone): void {
  try {
    localStorage.setItem(ACCENT_STORAGE_KEY, tone);
  } catch {
    // A blocked storage write should not prevent the visual change.
  }
  applyAccent(tone);
}

/** applyStoredAccent - Applies the saved tone during app bootstrap. */
export function applyStoredAccent(): void {
  applyAccent(getStoredAccent());
}
