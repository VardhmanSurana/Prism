import React, { useEffect, useRef, useState } from 'react';
import { Check, Eye, RefreshCw, RotateCcw } from 'lucide-react';
import { API_BASE, resolveUrl } from '../../constants';
import { Switch } from '../ui/Switch';
import {
  usePeopleSettingsStore,
  PeopleCardStyle,
  PeopleDensity,
  PeopleDefaultSort,
  AutoCoverMode,
} from '../../store/peopleSettingsStore';

/**
 * SectionLabel - Small uppercase mono label separating setting groups.
 */
const SectionLabel: React.FC<{ children: React.ReactNode }> = ({ children }) => (
  <p className="font-mono text-[9px] uppercase tracking-[0.16em] text-[#78716c]">{children}</p>
);

/**
 * ToggleRow - Label + description with a switch on the right.
 */
const ToggleRow: React.FC<{
  label: string;
  description: string;
  checked: boolean;
  onChange: (value: boolean) => void;
}> = ({ label, description, checked, onChange }) => (
  <div className="flex items-center justify-between gap-4">
    <div className="min-w-0">
      <p className="text-xs font-medium text-[#f5f0ed]">{label}</p>
      <p className="text-[11px] text-[#78716c] mt-0.5">{description}</p>
    </div>
    <Switch
      label=""
      compact
      ariaLabel={label}
      checked={checked}
      onToggle={() => onChange(!checked)}
    />
  </div>
);

/**
 * SegmentedControl - Compact option switcher.
 */
function SegmentedControl<T extends string>({
  options,
  value,
  onChange,
  ariaLabel,
}: {
  options: { label: string; value: T }[];
  value: T;
  onChange: (value: T) => void;
  ariaLabel: string;
}) {
  return (
    <div
      role="radiogroup"
      aria-label={ariaLabel}
      className="inline-flex items-center gap-1 p-0.5 rounded-full bg-[#100e0d] border border-white/[0.08]"
    >
      {options.map((option) => (
        <button
          key={option.value}
          type="button"
          role="radio"
          aria-checked={value === option.value}
          onClick={() => onChange(option.value)}
          className={`px-3 py-1 rounded-full text-[11px] font-medium transition-colors cursor-pointer ${
            value === option.value
              ? 'bg-[#2c2928] text-[#f5f0ed]'
              : 'text-[#998f8a] hover:text-[#e7e1df]'
          }`}
        >
          {option.label}
        </button>
      ))}
    </div>
  );
}

/**
 * StylePreview - Miniature renderings of the three People card styles.
 */
function StylePreview({ style }: { style: PeopleCardStyle }) {
  if (style === 'polaroid') {
    return (
      <div className="w-16 rounded-[3px] bg-[#f6f3ee] p-1 pb-3 shadow-md">
        <div className="w-full aspect-square rounded-[1px] bg-gradient-to-br from-[#8a7a6d] to-[#4d423a]" />
        <p className="mt-1.5 text-center font-serif italic text-[7px] leading-none text-[#2f2b28]">
          Name
        </p>
      </div>
    );
  }
  if (style === 'avatar') {
    return (
      <div className="w-16 rounded-lg bg-[#100e0d] border border-white/[0.08] p-1.5 flex flex-col items-center">
        <div className="w-10 h-10 rounded-full bg-gradient-to-br from-[#8a7a6d] to-[#3a322c]" />
        <div className="mt-1.5 w-full rounded-full bg-[#211f1e] border border-white/[0.08] py-0.5 px-1">
          <p className="text-center font-sans text-[6px] text-[#8ab4f8] leading-none truncate">
            Name
          </p>
        </div>
      </div>
    );
  }
  return (
    <div className="w-16 rounded-lg bg-[#100e0d] border border-white/[0.08] p-1">
      <div className="w-full aspect-[4/5] rounded-md bg-gradient-to-br from-[#8a7a6d] to-[#4d423a]" />
      <p className="mt-1 px-0.5 font-serif text-[7px] text-[#e7e1df] leading-none truncate">Name</p>
      <p className="mt-0.5 mb-0.5 px-0.5 font-mono text-[5px] text-[#998f8a] leading-none">N Photos</p>
    </div>
  );
}

const STYLE_OPTIONS: { value: PeopleCardStyle; label: string; description: string }[] = [
  { value: 'classic', label: 'Classic', description: 'Current editorial card' },
  { value: 'polaroid', label: 'Polaroid', description: 'White frame, handwritten name' },
  { value: 'avatar', label: 'Circle Avatar', description: 'Round portrait, name pill below' },
];

const DENSITY_OPTIONS: { label: string; value: PeopleDensity }[] = [
  { label: 'Compact', value: 'compact' },
  { label: 'Cozy', value: 'cozy' },
  { label: 'Comfortable', value: 'comfortable' },
];

const SORT_OPTIONS: { label: string; value: PeopleDefaultSort }[] = [
  { label: 'Most Photos', value: 'most_photos' },
  { label: 'Name A–Z', value: 'name_asc' },
  { label: 'Recent', value: 'recently_added' },
];

const AUTO_COVER_OPTIONS: { label: string; value: AutoCoverMode }[] = [
  { label: 'Most Recent', value: 'most_recent' },
  { label: 'Best Match', value: 'highest_confidence' },
  { label: 'Sharpest', value: 'sharpest' },
];

/**
 * PeopleSettings - People tab behavior and appearance preferences.
 *
 * Display preferences persist locally; the face match confidence persists in
 * the backend settings table and applies on the next clustering run.
 */
export const PeopleSettings: React.FC = () => {
  const {
    minFaces,
    setMinFaces,
    matchThreshold,
    setMatchThreshold,
    minFaceConfidence,
    setMinFaceConfidence,
    minFaceSizePx,
    setMinFaceSizePx,
    autoCoverMode,
    setAutoCoverMode,
    commitMatchThreshold,
    fetchMatchThreshold,
    isSavingThreshold,
    thresholdSaveError,
    cardStyle,
    setCardStyle,
    density,
    setDensity,
    hideUnnamed,
    setHideUnnamed,
    showCounts,
    setShowCounts,
    defaultSort,
    setDefaultSort,
    showFaceBoxesInLightbox,
    setShowFaceBoxesInLightbox,
    hiddenPeople,
    unhidePerson,
    unhideAllPeople,
  } = usePeopleSettingsStore();

  const [videoFaceScanning, setVideoFaceScanning] = useState(true);
  const [savingVideoFace, setSavingVideoFace] = useState(false);
  const [isRescanningFaces, setIsRescanningFaces] = useState(false);
  const [rescanStatus, setRescanStatus] = useState<string | null>(null);

  const committedThreshold = useRef<number | null>(null);

  useEffect(() => {
    fetchMatchThreshold();
    (async () => {
      try {
        const res = await fetch(`${API_BASE}/api/v1/settings/general`);
        if (res.ok) {
          const data = await res.json();
          if (typeof data.ENABLE_VIDEO_FACE === 'boolean') {
            setVideoFaceScanning(data.ENABLE_VIDEO_FACE);
          }
        }
      } catch {
        // Ignore non-critical settings fetch failure.
      }
    })();
  }, [fetchMatchThreshold]);

  const handleToggleVideoFace = async (next: boolean) => {
    setVideoFaceScanning(next);
    setSavingVideoFace(true);
    try {
      const currentRes = await fetch(`${API_BASE}/api/v1/settings/general`);
      const current = currentRes.ok ? await currentRes.json() : {};
      await fetch(`${API_BASE}/api/v1/settings/general`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ ...current, ENABLE_VIDEO_FACE: next }),
      });
    } catch {
      setVideoFaceScanning(!next);
    } finally {
      setSavingVideoFace(false);
    }
  };

  useEffect(() => {
    if (committedThreshold.current === null) {
      committedThreshold.current = matchThreshold;
    }
  }, [matchThreshold]);

  /**
   * handleThresholdCommit - Pushes the slider value to the backend on release.
   */
  const handleThresholdCommit = () => {
    if (
      committedThreshold.current !== null &&
      Math.abs(committedThreshold.current - matchThreshold) < 1e-6
    ) {
      return;
    }
    committedThreshold.current = matchThreshold;
    void commitMatchThreshold();
  };

  const handleRescanAllFaces = async () => {
    if (isRescanningFaces) return;
    setIsRescanningFaces(true);
    setRescanStatus(null);
    try {
      const res = await fetch(`${API_BASE}/api/v1/people/rescan-all`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
      });
      if (!res.ok) {
        throw new Error(`Failed to queue rescan (${res.status})`);
      }
      const data = await res.json();
      const count = typeof data.photos_queued === 'number' ? data.photos_queued : 0;
      setRescanStatus(`Queued ${count} ${count === 1 ? 'photo' : 'photos'} for face rescan & clustering.`);
    } catch {
      setRescanStatus('Failed to start face rescan. Please try again.');
    } finally {
      setIsRescanningFaces(false);
    }
  };

  const thresholdPercent = Math.round(matchThreshold * 100);

  return (
    <div className="space-y-6">
      {/* ── Identity Grouping ── */}
      <div className="flex flex-col gap-3">
        <SectionLabel>Identity Grouping</SectionLabel>

        <div className="flex flex-col gap-2">
          <div className="flex items-center justify-between gap-3">
            <label className="text-xs font-medium text-[#f5f0ed]">
              Face Match Confidence
            </label>
            <span className="px-3 py-1 rounded-full bg-[#2c2928] text-xs font-mono text-[#f5f0ed] border border-white/5 shrink-0">
              {thresholdPercent}%
            </span>
          </div>
          <input
            type="range"
            min={30}
            max={65}
            step={1}
            value={thresholdPercent}
            aria-label="Face match confidence"
            onChange={(e) => setMatchThreshold(Number(e.target.value) / 100)}
            onPointerUp={handleThresholdCommit}
            onKeyUp={handleThresholdCommit}
            onBlur={handleThresholdCommit}
            className="w-full h-2 bg-[#100e0d] rounded-lg appearance-none cursor-pointer accent-[#e5e2e0]"
          />
          <span className="text-[11px] text-[#78716c] leading-relaxed">
            How similar two faces must be to count as the same person. Higher values split
            similar-looking people into separate identities and send more borderline faces to
            triage; lower values merge more aggressively. Applies on the next clustering scan
            (&ldquo;Discover &amp; Cluster Faces&rdquo; above).
          </span>
          {(thresholdSaveError || isSavingThreshold) && (
            <span
              role="status"
              className={`text-[11px] font-mono ${
                thresholdSaveError ? 'text-rose-400' : 'text-[#78716c]'
              }`}
            >
              {thresholdSaveError ?? 'Saving…'}
            </span>
          )}
        </div>

        {/* Minimum Face Detection Confidence */}
        <div className="flex flex-col gap-2 pt-2">
          <div className="flex items-center justify-between gap-3">
            <label className="text-xs font-medium text-[#f5f0ed]">
              Minimum Face Detection Quality
            </label>
            <span className="px-3 py-1 rounded-full bg-[#2c2928] text-xs font-mono text-[#f5f0ed] border border-white/5 shrink-0">
              {Math.round(minFaceConfidence * 100)}%
            </span>
          </div>
          <input
            type="range"
            min={30}
            max={95}
            step={1}
            value={Math.round(minFaceConfidence * 100)}
            aria-label="Minimum face detection quality"
            onChange={(e) => setMinFaceConfidence(Number(e.target.value) / 100)}
            onPointerUp={() => void commitMatchThreshold()}
            onKeyUp={() => void commitMatchThreshold()}
            onBlur={() => void commitMatchThreshold()}
            className="w-full h-2 bg-[#100e0d] rounded-lg appearance-none cursor-pointer accent-[#e5e2e0]"
          />
          <span className="text-[11px] text-[#78716c] leading-relaxed">
            Ignores low-confidence or heavily blurred detections below this threshold during clustering.
          </span>
        </div>

        {/* Minimum Face Size */}
        <div className="flex flex-col gap-2 pt-1">
          <div className="flex items-center justify-between gap-3">
            <label className="text-xs font-medium text-[#f5f0ed]">
              Minimum Face Size
            </label>
            <span className="px-3 py-1 rounded-full bg-[#2c2928] text-xs font-mono text-[#f5f0ed] border border-white/5 shrink-0">
              {minFaceSizePx}px
            </span>
          </div>
          <input
            type="range"
            min={20}
            max={200}
            step={5}
            value={minFaceSizePx}
            aria-label="Minimum face detection size in pixels"
            onChange={(e) => setMinFaceSizePx(Number(e.target.value))}
            onPointerUp={() => void commitMatchThreshold()}
            onKeyUp={() => void commitMatchThreshold()}
            onBlur={() => void commitMatchThreshold()}
            className="w-full h-2 bg-[#100e0d] rounded-lg appearance-none cursor-pointer accent-[#e5e2e0]"
          />
          <span className="text-[11px] text-[#78716c] leading-relaxed">
            Filters out tiny background crowd faces smaller than {minFaceSizePx}px.
          </span>
        </div>

        <div className="pt-1">
          <ToggleRow
            label="Video Face Scanning"
            description={
              savingVideoFace
                ? 'Saving video face scanning preference…'
                : 'Detect and cluster faces inside video clips in addition to still photos.'
            }
            checked={videoFaceScanning}
            onChange={(val) => void handleToggleVideoFace(val)}
          />
        </div>
      </div>

      <div className="w-full h-px bg-white/5" />

      {/* ── Who Appears in the People Tab ── */}
      <div className="flex flex-col gap-4">
        <SectionLabel>Who Appears in the People Tab</SectionLabel>

        <div className="flex flex-col gap-2">
          <div className="flex items-center justify-between gap-3">
            <label className="text-xs font-medium text-[#f5f0ed]">
              Minimum Recognized Faces
            </label>
            <span className="px-3 py-1 rounded-full bg-[#2c2928] text-xs font-mono text-[#f5f0ed] border border-white/5 shrink-0">
              {minFaces} {minFaces === 1 ? 'Face' : 'Faces'}
            </span>
          </div>
          <input
            type="range"
            min={1}
            max={10}
            step={1}
            value={minFaces}
            aria-label="Minimum recognized faces for a person to be displayed"
            onChange={(e) => setMinFaces(Number(e.target.value))}
            className="w-full h-2 bg-[#100e0d] rounded-lg appearance-none cursor-pointer accent-[#e5e2e0]"
          />
          <span className="text-[11px] text-[#78716c] leading-relaxed">
            People with fewer recognized appearances are hidden from the People tab until enough
            faces are detected.
          </span>
        </div>

        <ToggleRow
          label="Hide Unnamed People"
          description="Only show identities you have named; auto-generated clusters stay out of the grid."
          checked={hideUnnamed}
          onChange={setHideUnnamed}
        />
        <ToggleRow
          label="Show Photo Counts"
          description="Display the number of recognized photos and videos under each name."
          checked={showCounts}
          onChange={setShowCounts}
        />
      </div>

      <div className="w-full h-px bg-white/5" />

      {/* ── Card Appearance ── */}
      <div className="flex flex-col gap-4">
        <SectionLabel>Card Appearance</SectionLabel>

        <div className="flex flex-col gap-2">
          <label className="text-xs font-medium text-[#f5f0ed]">Face Card Style</label>
          <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
            {STYLE_OPTIONS.map((option) => {
              const selected = cardStyle === option.value;
              return (
                <button
                  key={option.value}
                  type="button"
                  aria-pressed={selected}
                  onClick={() => setCardStyle(option.value)}
                  className={`flex items-center gap-3 p-3 rounded-xl border text-left transition-colors cursor-pointer ${
                    selected
                      ? 'bg-[#2c2928] border-white/15'
                      : 'bg-[#1d1b1a] border-white/5 hover:border-white/10'
                  }`}
                >
                  <StylePreview style={option.value} />
                  <span className="min-w-0">
                    <span className="flex items-center gap-1.5 text-xs font-medium text-[#f5f0ed]">
                      {option.label}
                      {selected && <Check size={12} className="text-emerald-400 shrink-0" />}
                    </span>
                    <span className="block text-[10px] text-[#78716c] mt-0.5 leading-snug">
                      {option.description}
                    </span>
                  </span>
                </button>
              );
            })}
          </div>
        </div>

        <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-2">
          <div>
            <p className="text-xs font-medium text-[#f5f0ed]">Grid Density</p>
            <p className="text-[11px] text-[#78716c] mt-0.5">
              How many cards fit across the People tab.
            </p>
          </div>
          <SegmentedControl
            options={DENSITY_OPTIONS}
            value={density}
            onChange={setDensity}
            ariaLabel="Grid density"
          />
        </div>

        <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-2">
          <div>
            <p className="text-xs font-medium text-[#f5f0ed]">Default Sort Order</p>
            <p className="text-[11px] text-[#78716c] mt-0.5">
              Initial ordering when the People tab opens.
            </p>
          </div>
          <SegmentedControl
            options={SORT_OPTIONS}
            value={defaultSort}
            onChange={setDefaultSort}
            ariaLabel="Default sort order"
          />
        </div>

        <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-2">
          <div>
            <p className="text-xs font-medium text-[#f5f0ed]">Auto-Cover Selection Mode</p>
            <p className="text-[11px] text-[#78716c] mt-0.5">
              How each person&apos;s default portrait is chosen when no manual cover is set.
            </p>
          </div>
          <SegmentedControl
            options={AUTO_COVER_OPTIONS}
            value={autoCoverMode}
            onChange={setAutoCoverMode}
            ariaLabel="Auto-cover selection mode"
          />
        </div>

        <ToggleRow
          label="Show Face Bounding Boxes in Lightbox"
          description="Automatically display detected face frames and name tags when viewing a photo."
          checked={showFaceBoxesInLightbox}
          onChange={setShowFaceBoxesInLightbox}
        />
      </div>

      <div className="w-full h-px bg-white/5" />

      {/* ── Library Face Rescan ── */}
      <div className="flex flex-col gap-3">
        <SectionLabel>Library Face Rescan</SectionLabel>
        <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3 rounded-xl border border-white/5 bg-[#1a1817] px-4 py-3">
          <div className="min-w-0">
            <p className="text-xs font-medium text-[#f5f0ed]">
              Rescan Faces in Every Photo
            </p>
            <p className="text-[11px] text-[#78716c] mt-0.5 leading-relaxed">
              Clears existing face detections and rebuilds people clusters across your entire library.
            </p>
            {rescanStatus && (
              <p role="status" className="text-[11px] font-mono text-[#a8a29e] mt-1.5">
                {rescanStatus}
              </p>
            )}
          </div>
          <button
            type="button"
            onClick={() => void handleRescanAllFaces()}
            disabled={isRescanningFaces}
            className="inline-flex items-center justify-center gap-1.5 px-3.5 py-2 rounded-full bg-[#2c2928] hover:bg-[#373433] disabled:opacity-50 text-xs font-medium text-[#f5f0ed] border border-white/10 transition-colors shrink-0 cursor-pointer"
          >
            <RefreshCw size={13} className={isRescanningFaces ? 'animate-spin' : ''} />
            <span>{isRescanningFaces ? 'Queuing…' : 'Rescan Every Photo'}</span>
          </button>
        </div>
      </div>

      <div className="w-full h-px bg-white/5" />

      {/* ── Hidden People Manager ── */}
      <div className="flex flex-col gap-3">
        <div className="flex items-center justify-between gap-2">
          <SectionLabel>Hidden People Manager</SectionLabel>
          {hiddenPeople.length > 0 && (
            <button
              type="button"
              onClick={unhideAllPeople}
              className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-[#2c2928] hover:bg-[#373433] text-[11px] font-mono text-[#e7e1df] border border-white/10 transition-colors cursor-pointer"
            >
              <RotateCcw size={11} />
              Restore All ({hiddenPeople.length})
            </button>
          )}
        </div>

        {hiddenPeople.length === 0 ? (
          <p className="text-[11px] text-[#78716c] rounded-xl border border-white/5 bg-[#1a1817] px-3.5 py-3">
            No hidden people. Use &ldquo;Hide from People&rdquo; in any person card&apos;s menu to hide them from the grid.
          </p>
        ) : (
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
            {hiddenPeople.map((person) => (
              <div
                key={person.id}
                className="flex items-center justify-between gap-3 rounded-xl border border-white/5 bg-[#1a1817] px-3 py-2"
              >
                <div className="flex items-center gap-2.5 min-w-0">
                  {person.thumbnail ? (
                    <img
                      src={resolveUrl(person.thumbnail)}
                      alt={person.name}
                      className="w-8 h-8 rounded-full object-cover bg-[#2c2928] shrink-0"
                    />
                  ) : (
                    <div className="w-8 h-8 rounded-full bg-[#2c2928] shrink-0" />
                  )}
                  <span className="text-xs font-medium text-[#e7e1df] truncate">
                    {person.name}
                  </span>
                </div>
                <button
                  type="button"
                  onClick={() => unhidePerson(person.id)}
                  className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[#2c2928] hover:bg-[#373433] text-[11px] font-mono text-[#f5f0ed] border border-white/10 transition-colors shrink-0 cursor-pointer"
                >
                  <Eye size={11} />
                  Unhide
                </button>
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
};
