import React, { useCallback, useEffect, useState, useMemo } from 'react';
import {
  KeyRound,
  RefreshCw,
  Save,
  ShieldCheck,
  AlertTriangle,
  Download,
  RotateCcw,
  Cpu,
  Folder,
  Search,
  Sliders,
  Filter,
  ShieldAlert,
  Upload,
  Layers,
  Server,
} from 'lucide-react';
import { API_BASE } from '../../constants';
import { settingsRegistry, type ResolvedSetting } from '@/services/settingsRegistry';
import { Dropdown } from '../ui/Dropdown';
import { RelayPairingModal } from '../network/RelayPairingModal';

interface AdvancedConfig {
  upload_dir?: string | null;
  thumbnails_dir?: string | null;
  models_dir?: string | null;
  plugins_dir?: string | null;
  map_cache_dir?: string | null;
  gpu_mode?: string | null;
  updater_enabled: boolean;
  updater_check_interval_minutes: number;
  updater_android_manifest_url?: string | null;
  updater_desktop_manifest_url?: string | null;
  thumb_format?: 'jpeg' | 'webp';
  relay_url?: string | null;
  relay_device?: string | null;
  worker_concurrency?: number | null;
  allowed_origins?: string[];
  whisper_model?: string | null;
  embedding_model?: string | null;
  semantic_max_distance?: number | null;
  packs_dir?: string | null;
}

interface AdvancedSettingsResponse {
  config: AdvancedConfig;
  secrets: {
    api_key_masked: string;
    agent_api_key_masked?: string;
    relay_token_masked?: string;
    relay_token_set?: boolean;
    relay_secret_masked?: string;
    relay_secret_set?: boolean;
  };
  vault_initialized: boolean;
  backend: string;
  port: number;
}

const DEFAULT_DESKTOP_MANIFEST =
  'https://github.com/VardhmanSurana/Prism/releases/latest/download/latest.json';
const DEFAULT_ANDROID_MANIFEST =
  'https://github.com/VardhmanSurana/Prism/releases/latest/download/android-latest.json';

const LAYER_BADGES = {
  default: { label: 'Default', bg: 'bg-zinc-800 text-zinc-400 border-zinc-700' },
  user: { label: 'User', bg: 'bg-blue-500/10 text-blue-400 border-blue-500/20' },
  workspace: { label: 'Workspace', bg: 'bg-purple-500/10 text-purple-400 border-purple-500/20' },
  project: { label: 'Project', bg: 'bg-amber-500/10 text-amber-400 border-amber-500/20' },
};

export const AdvancedSettings: React.FC = () => {
  const [config, setConfig] = useState<AdvancedConfig | null>(null);
  const [masked, setMasked] = useState<AdvancedSettingsResponse['secrets'] | null>(null);
  const [agentKeyInput, setAgentKeyInput] = useState('');
  const [relayTokenInput, setRelayTokenInput] = useState('');
  const [relaySecretInput, setRelaySecretInput] = useState('');
  const [testingRelay, setTestingRelay] = useState(false);
  const [relayTestResult, setRelayTestResult] = useState<string | null>(null);
  const [relayPairingOpen, setRelayPairingOpen] = useState(false);
  const [saving, setSaving] = useState(false);
  const [status, setStatus] = useState<{ type: 'ok' | 'error' | 'info'; message: string } | null>(null);
  const [loading, setLoading] = useState(true);

  // Search and Filter State
  const [searchQuery, setSearchQuery] = useState('');
  const [onlyChanged, setOnlyChanged] = useState(false);
  const [selectedCategory, setSelectedCategory] = useState<string>('all');

  // Update check state
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [updateStatusText, setUpdateStatusText] = useState<string | null>(null);

  // Registry Settings
  const [registrySettings, setRegistrySettings] = useState<ResolvedSetting[]>([]);

  const reloadRegistry = useCallback(() => {
    setRegistrySettings(settingsRegistry.resolveAll());
  }, []);

  useEffect(() => {
    reloadRegistry();
    return settingsRegistry.subscribe(reloadRegistry);
  }, [reloadRegistry]);

  const fetchSettings = useCallback(async () => {
    setLoading(true);
    try {
      const res = await fetch(`${API_BASE}/api/v1/settings/advanced`);
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const data = (await res.json()) as AdvancedSettingsResponse;
      setConfig(data.config);
      setMasked(data.secrets);
    } catch (e) {
      console.error('[AdvancedSettings] load failed:', e);
      setStatus({ type: 'error', message: 'Failed to load advanced settings.' });
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void fetchSettings();
  }, [fetchSettings]);

  const update = (patch: Partial<AdvancedConfig>) =>
    setConfig((c) => (c ? { ...c, ...patch } : c));

  const save = async () => {
    if (!config) return;
    setSaving(true);
    setStatus(null);
    try {
      const res = await fetch(`${API_BASE}/api/v1/settings/advanced`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          config,
          agent_api_key: agentKeyInput ? agentKeyInput : undefined,
          relay_token: relayTokenInput ? relayTokenInput : undefined,
          relay_secret: relaySecretInput ? relaySecretInput : undefined,
        }),
      });
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      setAgentKeyInput('');
      setRelayTokenInput('');
      setRelaySecretInput('');
      setStatus({ type: 'ok', message: 'Settings saved. Changes to storage, network and compute settings apply after restart.' });
      await fetchSettings();
    } catch (e) {
      console.error('[AdvancedSettings] save failed:', e);
      setStatus({ type: 'error', message: 'Failed to save settings.' });
    } finally {
      setSaving(false);
    }
  };

  /**
   * Download the portable profile (`.prismprofile`): advanced config minus
   * machine-specific paths plus the general settings flags.
   */
  const exportProfile = async () => {
    setStatus(null);
    try {
      const res = await fetch(`${API_BASE}/api/v1/settings/profile`);
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const profile = await res.json();
      const blob = new Blob([JSON.stringify(profile, null, 2)], { type: 'application/json' });
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = 'prism.prismprofile';
      a.click();
      URL.revokeObjectURL(url);
      setStatus({ type: 'ok', message: 'Profile exported. Storage paths stay on this machine.' });
    } catch (e) {
      console.error('[AdvancedSettings] profile export failed:', e);
      setStatus({ type: 'error', message: 'Failed to export the settings profile.' });
    }
  };

  /** Apply a `.prismprofile` file over the current settings. */
  const importProfile = async (file: File) => {
    setSaving(true);
    setStatus(null);
    try {
      const profile = JSON.parse(await file.text());
      const res = await fetch(`${API_BASE}/api/v1/settings/profile`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ profile, only_missing: false }),
      });
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      setStatus({ type: 'ok', message: 'Profile imported. Restart to apply directory-independent changes.' });
      await fetchSettings();
    } catch (e) {
      console.error('[AdvancedSettings] profile import failed:', e);
      setStatus({ type: 'error', message: 'Failed to import the settings profile.' });
    } finally {
      setSaving(false);
    }
  };

  const handleCheckUpdateNow = async () => {
    setCheckingUpdate(true);
    setUpdateStatusText('Checking for latest updates...');
    try {
      const isAndroid = typeof navigator !== 'undefined' && /Android/i.test(navigator.userAgent);
      const isTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

      if (isTauri && !isAndroid) {
        try {
          const { check } = await import('@tauri-apps/plugin-updater');
          const result = await check();
          if (result) {
            setUpdateStatusText(`Update ${result.version} is available! Use the update notification to install.`);
          } else {
            setUpdateStatusText('Your desktop application is up to date.');
          }
        } catch (err) {
          setUpdateStatusText(`Desktop updater check: ${String(err)}`);
        }
      } else {
        const endpoint = isAndroid
          ? config?.updater_android_manifest_url || DEFAULT_ANDROID_MANIFEST
          : config?.updater_desktop_manifest_url || DEFAULT_DESKTOP_MANIFEST;

        const res = await fetch(endpoint, { cache: 'no-store' });
        if (res.ok) {
          const data = await res.json();
          const version = data.version || 'available';
          setUpdateStatusText(`Latest release verified on endpoint: v${version}.`);
        } else {
          setUpdateStatusText(`Release endpoint check returned HTTP ${res.status}.`);
        }
      }
    } catch (e) {
      setUpdateStatusText(`Update check error: ${String(e)}`);
    } finally {
      setCheckingUpdate(false);
    }
  };

  const testRelay = async () => {
    setTestingRelay(true);
    setRelayTestResult(null);
    try {
      const res = await fetch(`${API_BASE}/api/v1/settings/relay/test`, { method: 'POST' });
      const data = await res.json().catch(() => null);
      if (!res.ok) {
        setRelayTestResult(data?.error || `Relay test failed (HTTP ${res.status}).`);
      } else {
        setRelayTestResult(data?.message || (data?.ok ? 'Relay reachable.' : 'Relay unreachable.'));
      }
    } catch (e) {
      setRelayTestResult(`Relay test failed: ${String(e)}`);
    } finally {
      setTestingRelay(false);
    }
  };

  const copyRelayPairingLink = async () => {
    try {
      const res = await fetch(`${API_BASE}/api/v1/settings/relay/pairing-link`);
      const data = await res.json().catch(() => null);
      if (!res.ok || !data?.link) {
        setRelayTestResult(data?.error || `Could not create pairing link (HTTP ${res.status}).`);
        return;
      }
      await navigator.clipboard.writeText(data.link);
      setRelayTestResult('Pairing link copied. Paste it on your phone or remote browser.');
    } catch (e) {
      setRelayTestResult(`Could not copy pairing link: ${String(e)}`);
    }
  };

  const handleExportSanitized = () => {
    const json = settingsRegistry.exportSanitized();
    const blob = new Blob([json], { type: 'application/json' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = `prism-preferences-${new Date().toISOString().slice(0, 10)}.json`;
    a.click();
    URL.revokeObjectURL(url);
    setStatus({ type: 'ok', message: 'Sanitized preferences exported (no secrets included).' });
  };

  const handleImport = () => {
    const input = document.createElement('input');
    input.type = 'file';
    input.accept = '.json';
    input.onchange = async (e) => {
      const file = (e.target as HTMLInputElement).files?.[0];
      if (!file) return;
      const text = await file.text();
      const res = settingsRegistry.importValidated(text);
      if (res.success) {
        setStatus({ type: 'ok', message: `Imported ${res.importedCount} settings successfully.` });
        reloadRegistry();
      } else {
        setStatus({ type: 'error', message: `Import failed: ${res.errors.join(', ')}` });
      }
    };
    input.click();
  };

  // Filter registry settings by search, category, and onlyChanged
  const filteredRegistry = useMemo(() => {
    return registrySettings.filter((s) => {
      if (onlyChanged && !s.isCustomized) return false;
      if (selectedCategory !== 'all' && s.definition.category !== selectedCategory) return false;
      if (!searchQuery) return true;
      const q = searchQuery.toLowerCase();
      return (
        s.definition.label.toLowerCase().includes(q) ||
        s.definition.description.toLowerCase().includes(q) ||
        s.definition.id.toLowerCase().includes(q)
      );
    });
  }, [registrySettings, onlyChanged, selectedCategory, searchQuery]);

  const categories = useMemo(() => {
    const set = new Set<string>();
    registrySettings.forEach((s) => set.add(s.definition.category));
    return ['all', ...Array.from(set)];
  }, [registrySettings]);

  if (loading) {
    return (
      <div className="flex items-center gap-2 font-mono text-xs text-[#78716c] p-4">
        <RefreshCw size={14} className="animate-spin" /> Loading advanced settings...
      </div>
    );
  }

  if (!config) {
    return (
      <div className="font-mono text-xs text-[#f87171] p-4">
        Advanced settings unavailable (backend not reachable).
      </div>
    );
  }

  return (
    <div className="space-y-6 w-full pb-12">
      {/* Top Header & Search Bar */}
      <div className="flex flex-col md:flex-row gap-3 items-stretch md:items-center justify-between">
        <div className="relative flex-1">
          <Search className="absolute left-3 top-1/2 -translate-y-1/2 w-4 h-4 text-[#78716c]" />
          <input
            type="text"
            placeholder="Search all settings (e.g. preview, proxy, theme, vault)..."
            value={searchQuery}
            onChange={(e) => setSearchQuery(e.target.value)}
            className="w-full bg-[#171615] border border-[rgba(255,255,255,0.06)] rounded-xl pl-9 pr-3 py-2 text-xs text-[#f5f0ed] focus:outline-none focus:border-[#e5a93c]"
          />
        </div>

        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={() => setOnlyChanged(!onlyChanged)}
            className={`inline-flex items-center gap-1.5 rounded-xl border px-3 py-2 text-xs font-mono transition ${
              onlyChanged
                ? 'border-[#e5a93c] bg-[#e5a93c]/10 text-[#e5a93c]'
                : 'border-[rgba(255,255,255,0.06)] bg-[#171615] text-[#a8a29e] hover:border-white/20'
            }`}
          >
            <Filter size={13} />
            <span>Changed from Defaults {onlyChanged && '✓'}</span>
          </button>

          <button
            type="button"
            onClick={handleExportSanitized}
            className="inline-flex items-center gap-1.5 rounded-xl border border-[rgba(255,255,255,0.06)] bg-[#171615] px-3 py-2 text-xs font-mono text-[#a8a29e] hover:border-white/20 transition"
            title="Export sanitized configuration without passwords/API keys"
          >
            <Download size={13} />
            <span>Export</span>
          </button>

          <button
            type="button"
            onClick={handleImport}
            className="inline-flex items-center gap-1.5 rounded-xl border border-[rgba(255,255,255,0.06)] bg-[#171615] px-3 py-2 text-xs font-mono text-[#a8a29e] hover:border-white/20 transition"
            title="Import configuration JSON"
          >
            <Upload size={13} />
            <span>Import</span>
          </button>
        </div>
      </div>

      {/* Category Pills */}
      <div className="flex items-center gap-1.5 overflow-x-auto pb-1 text-xs font-mono">
        {categories.map((cat) => (
          <button
            key={cat}
            onClick={() => setSelectedCategory(cat)}
            className={`rounded-lg px-2.5 py-1 transition uppercase text-[10px] tracking-wider whitespace-nowrap ${
              selectedCategory === cat
                ? 'bg-[#e5a93c] text-black font-semibold'
                : 'bg-[#171615] text-[#78716c] hover:text-white'
            }`}
          >
            {cat}
          </button>
        ))}
      </div>

      {/* Layered Settings Registry View */}
      <section className="rounded-xl border border-[rgba(255,255,255,0.06)] bg-[#211f1e] p-5 space-y-4">
        <div className="flex items-center justify-between border-b border-[rgba(255,255,255,0.06)] pb-3">
          <div className="flex items-center gap-2">
            <Sliders size={16} className="text-[#e5a93c]" />
            <h3 className="font-mono text-xs uppercase tracking-wider text-[#a8a29e] font-medium">
              Layered Preferences ({filteredRegistry.length})
            </h3>
          </div>
          <span className="text-[11px] text-[#78716c] font-mono">
            Defaults → User → Workspace → Project
          </span>
        </div>

        <div className="space-y-4 divide-y divide-[rgba(255,255,255,0.06)]">
          {filteredRegistry.map((setting) => {
            const badge = LAYER_BADGES[setting.effectiveLayer];
            return (
              <div key={setting.definition.id} className="pt-3 first:pt-0 space-y-2">
                <div className="flex items-start justify-between gap-4">
                  <div>
                    <div className="flex items-center gap-2">
                      <span className="text-xs font-medium text-[#f5f0ed]">
                        {setting.definition.label}
                      </span>
                      <span className={`text-[10px] font-mono px-2 py-0.5 rounded-md border ${badge.bg}`}>
                        {badge.label} Layer
                      </span>
                      {setting.isCustomized && (
                        <span className="inline-flex items-center gap-1 text-[10px] font-mono text-amber-400">
                          <span className="h-1.5 w-1.5 rounded-full bg-amber-400" />
                          Customized
                        </span>
                      )}
                    </div>
                    <p className="text-[11px] text-[#78716c] mt-0.5">
                      {setting.definition.description}
                    </p>
                  </div>

                  {setting.isCustomized && (
                    <button
                      type="button"
                      onClick={() => settingsRegistry.resetUserValue(setting.definition.id)}
                      className="text-[11px] font-mono text-[#78716c] hover:text-amber-400 transition inline-flex items-center gap-1 shrink-0"
                      title="Reset setting to built-in default"
                    >
                      <RotateCcw size={11} />
                      <span>Reset</span>
                    </button>
                  )}
                </div>

                {/* Control Element */}
                <div className="w-full max-w-md">
                  {setting.definition.type === 'boolean' && (
                    <label className="flex items-center gap-2 cursor-pointer">
                      <input
                        type="checkbox"
                        checked={!!setting.value}
                        onChange={(e) => settingsRegistry.setUserValue(setting.definition.id, e.target.checked)}
                        className="h-4 w-4 accent-[#e5a93c]"
                      />
                      <span className="text-xs font-mono text-[#a8a29e]">
                        {setting.value ? 'Enabled' : 'Disabled'}
                      </span>
                    </label>
                  )}

                  {setting.definition.type === 'select' && (
                    <Dropdown
                      value={setting.value as string | number}
                      onChange={(val) => settingsRegistry.setUserValue(setting.definition.id, val)}
                      options={(setting.definition.options ?? []).map((opt) => ({
                        value: opt.value as string | number,
                        label: opt.label,
                      }))}
                      className="w-full"
                      triggerClassName="w-full rounded-lg px-2.5 py-1.5 text-xs"
                    />
                  )}

                  {setting.definition.type === 'number' && (
                    <input
                      type="number"
                      min={setting.definition.min}
                      max={setting.definition.max}
                      step={setting.definition.step}
                      value={setting.value}
                      onChange={(e) => settingsRegistry.setUserValue(setting.definition.id, Number(e.target.value))}
                      className="w-full bg-[#171615] border border-[rgba(255,255,255,0.06)] rounded-lg px-2.5 py-1.5 text-xs text-[#f5f0ed] focus:outline-none focus:border-[#e5a93c]"
                    />
                  )}

                  {setting.definition.type === 'string' && (
                    <input
                      type="text"
                      value={setting.value || ''}
                      onChange={(e) => settingsRegistry.setUserValue(setting.definition.id, e.target.value)}
                      className="w-full bg-[#171615] border border-[rgba(255,255,255,0.06)] rounded-lg px-2.5 py-1.5 text-xs text-[#f5f0ed] focus:outline-none focus:border-[#e5a93c]"
                    />
                  )}
                </div>
              </div>
            );
          })}
        </div>
      </section>

      {/* Zero-.env Cryptographic Security Vault */}
      <section className="rounded-xl border border-[rgba(255,255,255,0.06)] bg-[#211f1e] p-5 space-y-4">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            <KeyRound size={16} className="text-[#e5a93c]" />
            <h3 className="font-mono text-xs uppercase tracking-wider text-[#a8a29e] font-medium">
              Security & Cryptography
            </h3>
          </div>
          <span className="inline-flex items-center gap-1.5 rounded-full bg-emerald-500/10 px-2.5 py-0.5 text-[11px] font-mono font-medium text-emerald-400 border border-emerald-500/20">
            <ShieldCheck size={12} /> AES-256-GCM Active
          </span>
        </div>

        <p className="text-xs text-[#78716c]">
          All sensitive keys are automatically generated using hardware/OS entropy and encrypted at rest with AES-256-GCM. No .env file or manual configuration is required.
        </p>

        {/* AI Agent Provider API Key */}
        <label className="block space-y-1 pt-1">
          <div className="flex items-center justify-between">
            <span className="font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
              AI Agent Provider API Key (encrypted at rest)
            </span>
            {masked?.agent_api_key_masked && (
              <span className="font-mono text-[10px] text-[#78716c]">
                Current: {masked.agent_api_key_masked}
              </span>
            )}
          </div>
          <input
            type="password"
            autoComplete="off"
            placeholder={masked?.agent_api_key_masked ? 'Leave empty to keep current key' : 'Optional provider key (e.g. OpenAI/Anthropic)'}
            value={agentKeyInput}
            onChange={(e) => setAgentKeyInput(e.target.value)}
            className="w-full bg-[#171615] border border-[rgba(255,255,255,0.06)] rounded-lg px-3 py-2 text-sm text-[#f5f0ed] focus:outline-none focus:border-[#e5a93c]"
          />
        </label>
      </section>

      {/* In-App Auto Updates */}
      <section className="rounded-xl border border-[rgba(255,255,255,0.06)] bg-[#211f1e] p-5 space-y-4">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            <Download size={16} className="text-[#e5a93c]" />
            <h3 className="font-mono text-xs uppercase tracking-wider text-[#a8a29e] font-medium">
              In-App Auto Updates (Desktop & Mobile)
            </h3>
          </div>
          <button
            type="button"
            onClick={handleCheckUpdateNow}
            disabled={checkingUpdate}
            className="inline-flex items-center gap-1.5 rounded-lg border border-[rgba(255,255,255,0.06)] bg-[#171615] px-3 py-1.5 text-xs font-mono text-[#f5f0ed] hover:border-[#e5a93c] transition disabled:opacity-50"
          >
            <RefreshCw size={13} className={checkingUpdate ? 'animate-spin' : ''} />
            Check for Updates Now
          </button>
        </div>

        {updateStatusText && (
          <div className="rounded-lg bg-[#171615] border border-[rgba(255,255,255,0.06)] px-3 py-2 text-xs font-mono text-[#a8a29e]">
            {updateStatusText}
          </div>
        )}

        <label className="flex items-center justify-between gap-4 cursor-pointer">
          <div>
            <span className="text-sm text-[#f5f0ed]">Automatic update checks</span>
            <p className="text-xs text-[#78716c]">
              Automatically checks for new desktop & mobile builds and prompts for 1-click update.
            </p>
          </div>
          <input
            type="checkbox"
            checked={config.updater_enabled}
            onChange={(e) => update({ updater_enabled: e.target.checked })}
            className="h-4 w-4 accent-[#e5a93c]"
          />
        </label>

        <label className="block space-y-1">
          <span className="font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
            Check interval (minutes)
          </span>
          <input
            type="number"
            min={30}
            value={config.updater_check_interval_minutes}
            onChange={(e) => update({ updater_check_interval_minutes: Math.max(30, Number(e.target.value) || 720) })}
            className="w-full bg-[#171615] border border-[rgba(255,255,255,0.06)] rounded-lg px-3 py-2 text-sm text-[#f5f0ed] focus:outline-none focus:border-[#e5a93c]"
          />
        </label>

        <label className="block space-y-1">
          <span className="font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
            Desktop update manifest URL (optional override)
          </span>
          <input
            type="url"
            placeholder={DEFAULT_DESKTOP_MANIFEST}
            value={config.updater_desktop_manifest_url ?? ''}
            onChange={(e) => update({ updater_desktop_manifest_url: e.target.value || null })}
            className="w-full bg-[#171615] border border-[rgba(255,255,255,0.06)] rounded-lg px-3 py-2 text-sm text-[#f5f0ed] focus:outline-none focus:border-[#e5a93c]"
          />
        </label>

        <label className="block space-y-1">
          <span className="font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
            Android APK update manifest URL (optional override)
          </span>
          <input
            type="url"
            placeholder={DEFAULT_ANDROID_MANIFEST}
            value={config.updater_android_manifest_url ?? ''}
            onChange={(e) => update({ updater_android_manifest_url: e.target.value || null })}
            className="w-full bg-[#171615] border border-[rgba(255,255,255,0.06)] rounded-lg px-3 py-2 text-sm text-[#f5f0ed] focus:outline-none focus:border-[#e5a93c]"
          />
        </label>
      </section>

      {/* Compute & Hardware Acceleration */}
      <section className="rounded-xl border border-[rgba(255,255,255,0.06)] bg-[#211f1e] p-5 space-y-4">
        <div className="flex items-center gap-2">
          <Cpu size={16} className="text-[#e5a93c]" />
          <h3 className="font-mono text-xs uppercase tracking-wider text-[#a8a29e] font-medium">
            Compute & Hardware Acceleration
          </h3>
        </div>

        <div className="block space-y-1">
          <span className="block font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
            GPU Acceleration Mode <span className="normal-case">(applied on restart)</span>
          </span>
          <Dropdown
            value={config.gpu_mode ?? 'auto'}
            onChange={(val) => update({ gpu_mode: val })}
            options={[
              { value: 'auto', label: 'Auto-detect best hardware accelerator' },
              { value: 'cuda', label: 'NVIDIA CUDA (Dedicated GPU)' },
              { value: 'cpu', label: 'CPU Only (Low power / no dedicated GPU)' },
              { value: 'vulkan', label: 'Vulkan (Cross-platform compute)' },
              { value: 'rocm', label: 'AMD ROCm (Radeon GPU)' },
              { value: 'sycl', label: 'Intel SYCL (Intel Arc / Iris Xe)' },
            ]}
            className="w-full"
            triggerClassName="w-full rounded-lg px-3 py-2 text-sm"
          />
        </div>
        <div className="block space-y-1">
          <span className="block font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
            Thumbnail Storage Format <span className="normal-case">(applies immediately to new thumbnails)</span>
          </span>
          <Dropdown
            value={config.thumb_format ?? 'jpeg'}
            onChange={(val) => update({ thumb_format: val as 'jpeg' | 'webp' })}
            options={[
              { value: 'jpeg', label: 'JPEG (Default — fastest encoding, best local speed)' },
              { value: 'webp', label: 'WebP (Lossy — ~25–35% smaller files, slower encoding)' },
            ]}
            className="w-full"
            triggerClassName="w-full rounded-lg px-3 py-2 text-sm"
          />
          <p className="text-[11px] text-[#78716c]">
            Existing cached thumbnails stay untouched until cleared in Storage Cleanup.
          </p>
        </div>
      </section>

      {/* Server & network */}
      <section className="rounded-xl border border-[rgba(255,255,255,0.06)] bg-[#211f1e] p-5 space-y-4">
        <div className="flex items-center justify-between gap-3">
          <div className="flex items-center gap-2">
            <Server size={16} className="text-[#e5a93c]" />
            <h3 className="font-mono text-xs uppercase tracking-wider text-[#a8a29e] font-medium">
              Server &amp; Network <span className="text-[#78716c] normal-case">(applied on restart)</span>
            </h3>
          </div>
          <button
            type="button"
            onClick={() => void testRelay()}
            disabled={testingRelay}
            className="inline-flex items-center gap-1.5 rounded-lg border border-[rgba(255,255,255,0.06)] bg-[#171615] px-3 py-1.5 text-xs font-mono text-[#f5f0ed] hover:border-[#e5a93c] transition disabled:opacity-50"
            title="Tests the saved relay URL"
          >
            <RefreshCw size={13} className={testingRelay ? 'animate-spin' : ''} />
            Test relay
          </button>
        </div>

        <div className="grid gap-4 sm:grid-cols-2">
          <label className="block space-y-1">
            <span className="font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
              Relay URL (optional)
            </span>
            <input
              type="text"
              placeholder="wss://relay.example.com"
              value={config.relay_url ?? ''}
              onChange={(e) => update({ relay_url: e.target.value || null })}
              className="w-full bg-[#171615] border border-[rgba(255,255,255,0.06)] rounded-lg px-3 py-2 text-sm text-[#f5f0ed] focus:outline-none focus:border-[#e5a93c]"
            />
          </label>
          <label className="block space-y-1">
            <span className="font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
              Relay device id
            </span>
            <input
              type="text"
              placeholder="prism"
              value={config.relay_device ?? ''}
              onChange={(e) => update({ relay_device: e.target.value || null })}
              className="w-full bg-[#171615] border border-[rgba(255,255,255,0.06)] rounded-lg px-3 py-2 text-sm text-[#f5f0ed] focus:outline-none focus:border-[#e5a93c]"
            />
          </label>
        </div>

        <label className="block space-y-1">
          <div className="flex items-center justify-between">
            <span className="font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
              Relay token (encrypted at rest)
            </span>
            {masked?.relay_token_set && (
              <span className="font-mono text-[10px] text-[#78716c]">
                Current: {masked.relay_token_masked}
              </span>
            )}
          </div>
          <input
            type="password"
            autoComplete="off"
            placeholder={
              masked?.relay_token_set
                ? 'Leave empty to keep the current token'
                : 'Token issued by your relay server'
            }
            value={relayTokenInput}
            onChange={(e) => setRelayTokenInput(e.target.value)}
            className="w-full bg-[#171615] border border-[rgba(255,255,255,0.06)] rounded-lg px-3 py-2 text-sm text-[#f5f0ed] focus:outline-none focus:border-[#e5a93c]"
          />
        </label>

        <label className="block space-y-1">
          <div className="flex items-center justify-between">
            <span className="font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
              Relay E2E secret (never sent to the relay)
            </span>
            {masked?.relay_secret_set && (
              <span className="font-mono text-[10px] text-[#78716c]">
                Current: {masked.relay_secret_masked}
              </span>
            )}
          </div>
          <input
            type="password"
            autoComplete="off"
            placeholder={
              masked?.relay_secret_set
                ? 'Leave empty to keep the current secret'
                : 'Strong random secret shared with your remote clients'
            }
            value={relaySecretInput}
            onChange={(e) => setRelaySecretInput(e.target.value)}
            className="w-full bg-[#171615] border border-[rgba(255,255,255,0.06)] rounded-lg px-3 py-2 text-sm text-[#f5f0ed] focus:outline-none focus:border-[#e5a93c]"
          />
          <p className="text-[11px] text-[#78716c]">
            The tunnel only connects when a relay URL, token and E2E secret are all set.
          </p>
        </label>

        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={() => void copyRelayPairingLink()}
            className="inline-flex items-center gap-1.5 rounded-lg border border-[rgba(255,255,255,0.06)] bg-[#171615] px-3 py-1.5 text-xs font-mono text-[#f5f0ed] hover:border-[#e5a93c] transition"
          >
            Copy pairing link
          </button>
          <button
            type="button"
            onClick={() => setRelayPairingOpen(true)}
            className="inline-flex items-center gap-1.5 rounded-lg border border-[rgba(255,255,255,0.06)] bg-[#171615] px-3 py-1.5 text-xs font-mono text-[#f5f0ed] hover:border-[#e5a93c] transition"
          >
            Show QR code
          </button>
          <span className="text-[11px] text-[#78716c]">
            Scan on a phone or paste on a remote browser to connect through the encrypted relay.
          </span>
        </div>

        {relayTestResult && (
          <div className="rounded-lg bg-[#171615] border border-[rgba(255,255,255,0.06)] px-3 py-2 text-xs font-mono text-[#a8a29e]">
            {relayTestResult}
          </div>
        )}

        <div className="grid gap-4 sm:grid-cols-2">
          <label className="block space-y-1">
            <span className="font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
              Worker concurrency (1–64)
            </span>
            <input
              type="number"
              min={1}
              max={64}
              value={config.worker_concurrency ?? ''}
              placeholder="2"
              onChange={(e) =>
                update({
                  worker_concurrency: e.target.value === '' ? null : Number(e.target.value),
                })
              }
              className="w-full bg-[#171615] border border-[rgba(255,255,255,0.06)] rounded-lg px-3 py-2 text-sm text-[#f5f0ed] focus:outline-none focus:border-[#e5a93c]"
            />
          </label>
          <label className="block space-y-1">
            <span className="font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
              Semantic max distance (0–2)
            </span>
            <input
              type="number"
              min={0}
              max={2}
              step={0.01}
              value={config.semantic_max_distance ?? ''}
              placeholder="0.92"
              onChange={(e) =>
                update({
                  semantic_max_distance: e.target.value === '' ? null : Number(e.target.value),
                })
              }
              className="w-full bg-[#171615] border border-[rgba(255,255,255,0.06)] rounded-lg px-3 py-2 text-sm text-[#f5f0ed] focus:outline-none focus:border-[#e5a93c]"
            />
          </label>
        </div>

        <label className="block space-y-1">
          <span className="font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
            Allowed CORS origins (comma-separated; * allows all)
          </span>
          <input
            type="text"
            placeholder="https://photos.example.com, http://192.168.1.10:3005"
            value={(config.allowed_origins ?? []).join(', ')}
            onChange={(e) =>
              update({
                allowed_origins: e.target.value
                  .split(',')
                  .map((origin) => origin.trim())
                  .filter(Boolean),
              })
            }
            className="w-full bg-[#171615] border border-[rgba(255,255,255,0.06)] rounded-lg px-3 py-2 text-sm text-[#f5f0ed] focus:outline-none focus:border-[#e5a93c]"
          />
        </label>

        <div className="grid gap-4 sm:grid-cols-2">
          <label className="block space-y-1">
            <span className="font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
              Whisper model path (subtitles)
            </span>
            <input
              type="text"
              placeholder="models/ggml-small.en.bin"
              value={config.whisper_model ?? ''}
              onChange={(e) => update({ whisper_model: e.target.value || null })}
              className="w-full bg-[#171615] border border-[rgba(255,255,255,0.06)] rounded-lg px-3 py-2 text-sm text-[#f5f0ed] focus:outline-none focus:border-[#e5a93c]"
            />
          </label>
          <div className="block space-y-1">
            <span className="block font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
              Embedding engine
            </span>
            <Dropdown
              value={config.embedding_model ?? 'auto'}
              onChange={(val) => update({ embedding_model: val === 'auto' ? null : String(val) })}
              options={[
                { value: 'auto', label: 'Auto (EmbeddingGemma 2 when installed, else SigLIP 2)' },
                { value: 'embeddinggemma2', label: 'EmbeddingGemma 2' },
                { value: 'siglip2', label: 'SigLIP 2' },
              ]}
              className="w-full"
              triggerClassName="w-full rounded-lg px-3 py-2 text-sm"
            />
          </div>
        </div>

        <label className="block space-y-1">
          <span className="font-mono text-[10px] uppercase tracking-wider text-[#78716c]">
            Capability packs directory (defaults to &lt;models dir&gt;/packs)
          </span>
          <input
            type="text"
            value={config.packs_dir ?? ''}
            onChange={(e) => update({ packs_dir: e.target.value || null })}
            className="w-full bg-[#171615] border border-[rgba(255,255,255,0.06)] rounded-lg px-3 py-2 text-sm text-[#f5f0ed] focus:outline-none focus:border-[#e5a93c]"
          />
        </label>
      </section>

      {/* Storage directories */}
      <section className="rounded-xl border border-[rgba(255,255,255,0.06)] bg-[#211f1e] p-5 space-y-4">
        <div className="flex items-center gap-2">
          <Folder size={16} className="text-[#e5a93c]" />
          <h3 className="font-mono text-xs uppercase tracking-wider text-[#a8a29e] font-medium">
            Storage Directories <span className="text-[#78716c] normal-case">(applied on restart)</span>
          </h3>
        </div>

        {([
          ['upload_dir', 'Upload directory'],
          ['thumbnails_dir', 'Thumbnails cache directory'],
          ['models_dir', 'AI models directory'],
          ['plugins_dir', 'Plugins directory'],
          ['map_cache_dir', 'Offline map tile cache directory'],
        ] as const).map(([field, label]) => (
          <label key={field} className="block space-y-1">
            <span className="font-mono text-[10px] uppercase tracking-wider text-[#78716c]">{label}</span>
            <input
              type="text"
              value={config[field] ?? ''}
              onChange={(e) => update({ [field]: e.target.value || null } as Partial<AdvancedConfig>)}
              className="w-full bg-[#171615] border border-[rgba(255,255,255,0.06)] rounded-lg px-3 py-2 text-sm text-[#f5f0ed] focus:outline-none focus:border-[#e5a93c]"
            />
          </label>
        ))}
      </section>

      {status && (
        <div
          className={`flex items-center gap-2 font-mono text-xs rounded-lg px-3 py-2 border ${
            status.type === 'ok'
              ? 'text-emerald-400 border-emerald-500/20 bg-emerald-500/10'
              : 'text-[#f87171] border-red-500/20 bg-red-500/10'
          }`}
        >
          {status.type === 'ok' ? <ShieldCheck size={13} /> : <AlertTriangle size={13} />}
          {status.message}
        </div>
      )}

      <div className="flex flex-wrap items-center gap-2">
        <button
          type="button"
          onClick={save}
          disabled={saving}
          className="inline-flex items-center gap-2 rounded-lg bg-[#e5a93c] px-4 py-2 text-xs font-bold text-black transition hover:opacity-90 disabled:opacity-50"
        >
          {saving ? <RefreshCw size={14} className="animate-spin" /> : <Save size={14} />}
          {saving ? 'Saving...' : 'Save Advanced Settings'}
        </button>
        <button
          type="button"
          onClick={exportProfile}
          className="inline-flex items-center gap-2 rounded-lg border border-[rgba(255,255,255,0.08)] px-4 py-2 text-xs font-bold text-[#f5f0ed] transition hover:border-[#e5a93c] disabled:opacity-50"
        >
          <Download size={14} />
          Export Profile
        </button>
        <label className="inline-flex cursor-pointer items-center gap-2 rounded-lg border border-[rgba(255,255,255,0.08)] px-4 py-2 text-xs font-bold text-[#f5f0ed] transition hover:border-[#e5a93c]">
          <Upload size={14} />
          Import Profile
          <input
            type="file"
            accept=".prismprofile,.json,application/json"
            className="hidden"
            onChange={(e) => {
              const file = e.target.files?.[0];
              if (file) void importProfile(file);
              e.target.value = '';
            }}
          />
        </label>
      </div>
      <RelayPairingModal open={relayPairingOpen} onClose={() => setRelayPairingOpen(false)} />
    </div>
  );
};
