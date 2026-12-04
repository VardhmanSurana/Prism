import { create } from 'zustand';
import { API_BASE } from '../constants';

interface SettingsState {
  isAgentEnabled: boolean;
  setAgentEnabled: (enabled: boolean) => void;
  fetchSettings: () => Promise<void>;

  telemetryEnabled: boolean;
  telemetrySampleRate: number;
  telemetryResponseLogging: boolean;
  /** Last telemetry write failure, cleared by the next successful write. */
  telemetryError: string | null;
  fetchTelemetrySettings: () => Promise<void>;
  setTelemetryEnabled: (enabled: boolean) => Promise<boolean>;
  setTelemetrySampleRate: (rate: number) => Promise<boolean>;
  setTelemetryResponseLogging: (enabled: boolean) => Promise<boolean>;
}

/**
 * useSettingsStore - Hook managing settings store.
 */
export const useSettingsStore = create<SettingsState>((set, get) => ({
  isAgentEnabled: true,
  setAgentEnabled: (enabled) => set({ isAgentEnabled: enabled }),
  fetchSettings: async () => {
    try {
      const res = await fetch(`${API_BASE}/api/v1/settings/general`);
      if (res.ok) {
        const data = await res.json();
        set({ isAgentEnabled: !!data.ENABLE_AI_AGENT });
      }
    } catch (e) {
      console.error('Failed to fetch general settings:', e);
    }
  },

  telemetryEnabled: true,
  telemetrySampleRate: 10,
  telemetryResponseLogging: false,
  telemetryError: null,
  fetchTelemetrySettings: async () => {
    try {
      const res = await fetch(`${API_BASE}/api/v1/settings/telemetry`);
      if (res.ok) {
        const data = await res.json();
        if (typeof data.enabled === 'boolean') {
          set({ telemetryEnabled: data.enabled });
        }
        if (typeof data.sample_rate === 'number') {
          set({ telemetrySampleRate: data.sample_rate });
        }
        if (typeof data.response_logging === 'boolean') {
          set({ telemetryResponseLogging: data.response_logging });
        }
      }
    } catch (e) {
      console.error('Failed to fetch telemetry settings:', e);
    }
  },
  setTelemetryEnabled: async (enabled: boolean) => {
    const previous = get().telemetryEnabled;
    set({ telemetryEnabled: enabled, telemetryError: null });
    try {
      const res = await fetch(`${API_BASE}/api/v1/settings/telemetry`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ enabled }),
      });
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const data = await res.json();
      set({ telemetryEnabled: data.enabled ?? enabled, telemetryError: null });
      return true;
    } catch (e) {
      console.error('Failed to save telemetry enabled setting:', e);
      set({ telemetryEnabled: previous, telemetryError: 'Failed to save telemetry setting' });
      return false;
    }
  },
  setTelemetrySampleRate: async (rate: number) => {
    const previous = get().telemetrySampleRate;
    set({ telemetrySampleRate: rate, telemetryError: null });
    try {
      const res = await fetch(`${API_BASE}/api/v1/settings/telemetry`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ sample_rate: rate }),
      });
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const data = await res.json();
      set({ telemetrySampleRate: data.sample_rate ?? rate, telemetryError: null });
      return true;
    } catch (e) {
      console.error('Failed to save telemetry settings:', e);
      set({ telemetrySampleRate: previous, telemetryError: 'Failed to save telemetry setting' });
      return false;
    }
  },
  setTelemetryResponseLogging: async (enabled: boolean) => {
    const previous = get().telemetryResponseLogging;
    set({ telemetryResponseLogging: enabled, telemetryError: null });
    try {
      const res = await fetch(`${API_BASE}/api/v1/settings/telemetry`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ response_logging: enabled }),
      });
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const data = await res.json();
      set({ telemetryResponseLogging: data.response_logging ?? enabled, telemetryError: null });
      return true;
    } catch (e) {
      console.error('Failed to save telemetry response logging setting:', e);
      set({ telemetryResponseLogging: previous, telemetryError: 'Failed to save telemetry setting' });
      return false;
    }
  },
}));
