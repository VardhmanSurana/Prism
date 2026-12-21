import React, { useCallback, useEffect, useState } from 'react';
import { Check, Puzzle } from 'lucide-react';
import { API_BASE } from '../../constants';

/** One setting from a pack manifest's schema (`PackSettingDef` on the server). */
export interface PackSetting {
  key: string;
  label: string;
  description?: string | null;
  kind: 'bool' | 'number' | 'string' | 'select';
  default?: unknown;
  options?: string[];
  min?: number | null;
  max?: number | null;
  value: unknown;
}

export interface PackSettingsResponse {
  pack_id: string;
  settings: PackSetting[];
}

const api = (path: string) => `${API_BASE}/api/v1${path}`;

/**
 * Renders the schema-driven settings for one pack. Controls are chosen from
 * the manifest's `kind`, and every change is saved through the server, which
 * validates each value against the same schema before storing it.
 */
export const PackSettingsCard: React.FC<{ packId: string; title?: string }> = ({
  packId,
  title,
}) => {
  const [settings, setSettings] = useState<PackSetting[]>([]);
  const [drafts, setDrafts] = useState<Record<string, unknown>>({});
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);
  const [loaded, setLoaded] = useState(false);

  const load = useCallback(async () => {
    try {
      const res = await fetch(api(`/packs/${encodeURIComponent(packId)}/settings`));
      if (!res.ok) throw new Error(`Could not load settings (${res.status})`);
      const data = (await res.json()) as PackSettingsResponse;
      setSettings(data.settings);
      setDrafts({});
      setError(null);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setLoaded(true);
    }
  }, [packId]);

  useEffect(() => {
    void load();
  }, [load]);

  const currentValue = (s: PackSetting): unknown => (s.key in drafts ? drafts[s.key] : s.value);

  const save = async (key: string, value: unknown) => {
    setSaved(false);
    try {
      const res = await fetch(api(`/packs/${encodeURIComponent(packId)}/settings`), {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ values: { [key]: value } }),
      });
      if (!res.ok) {
        const text = await res.text();
        throw new Error(text || `Save failed (${res.status})`);
      }
      setDrafts((d) => {
        const next = { ...d };
        delete next[key];
        return next;
      });
      setSettings((list) => list.map((s) => (s.key === key ? { ...s, value } : s)));
      setSaved(true);
      setError(null);
    } catch (e) {
      // Revert the control to the last saved value.
      setDrafts((d) => {
        const next = { ...d };
        delete next[key];
        return next;
      });
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  if (!loaded || settings.length === 0) return null;

  return (
    <div className="p-4 rounded-xl border border-white/10 bg-[#171922] space-y-3">
      <div className="flex items-center justify-between">
        <div className="flex items-center gap-2 text-sm font-medium text-gray-200">
          <Puzzle size={14} />
          {title ?? `${packId} settings`}
        </div>
        {saved && (
          <span className="flex items-center gap-1 text-[11px] text-emerald-300">
            <Check size={12} /> Saved
          </span>
        )}
      </div>

      {error && (
        <div className="text-[11px] text-red-300 bg-red-500/10 border border-red-500/20 rounded-lg p-2">
          {error}
        </div>
      )}

      {settings.map((s) => {
        const value = currentValue(s);
        const id = `pack-${packId}-${s.key}`;
        return (
          <div key={s.key} className="flex items-start justify-between gap-4">
            <div className="min-w-0">
              <label htmlFor={id} className="block text-xs text-gray-200">
                {s.label}
              </label>
              {s.description && (
                <p className="text-[11px] text-gray-400 leading-relaxed">{s.description}</p>
              )}
            </div>

            {s.kind === 'bool' && (
              <input
                id={id}
                type="checkbox"
                checked={value === true}
                onChange={(e) => void save(s.key, e.target.checked)}
                className="mt-1 accent-cyan-400"
              />
            )}

            {s.kind === 'select' && (
              <select
                id={id}
                value={String(value ?? '')}
                onChange={(e) => void save(s.key, e.target.value)}
                className="bg-[#11131a] border border-white/10 rounded-md px-2 py-1 text-xs text-gray-200"
              >
                {(s.options ?? []).map((opt) => (
                  <option key={opt} value={opt}>
                    {opt}
                  </option>
                ))}
              </select>
            )}

            {s.kind === 'number' && (
              <input
                id={id}
                type="number"
                min={s.min ?? undefined}
                max={s.max ?? undefined}
                value={typeof value === 'number' ? value : ''}
                onChange={(e) => {
                  const n = Number(e.target.value);
                  if (e.target.value === '' || Number.isNaN(n)) return;
                  setDrafts((d) => ({ ...d, [s.key]: n }));
                }}
                onBlur={() => {
                  if (s.key in drafts) void save(s.key, drafts[s.key]);
                }}
                className="w-24 bg-[#11131a] border border-white/10 rounded-md px-2 py-1 text-xs text-gray-200"
              />
            )}

            {s.kind === 'string' && (
              <input
                id={id}
                type="text"
                value={String(value ?? '')}
                onChange={(e) => setDrafts((d) => ({ ...d, [s.key]: e.target.value }))}
                onBlur={() => {
                  if (s.key in drafts) void save(s.key, drafts[s.key]);
                }}
                className="w-48 bg-[#11131a] border border-white/10 rounded-md px-2 py-1 text-xs text-gray-200"
              />
            )}
          </div>
        );
      })}
    </div>
  );
};
