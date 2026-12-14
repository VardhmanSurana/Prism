import React, { useState, useMemo } from 'react';
import { motion, AnimatePresence } from 'framer-motion';
import {
  Search, ChevronDown, Check, X,
  LayoutGrid, List, Network,
  UserPlus, Radio, SkipForward, Layers
} from 'lucide-react';
import { Person } from './types';
import { PersonCard } from './PersonCard';
import { useAllPendingFaces } from './hooks';
import { resolveUrl, API_BASE } from '../../constants';
import { usePeopleSettingsStore, PeopleDensity } from '../../store/peopleSettingsStore';

interface PersonGridProps {
  people: Person[];
  isLoading: boolean;
  editingId: number | string | null;
  editName: string;
  onPersonClick: (person: Person) => void;
  onRefresh: () => void;
  onStartRename: (person: Person) => void;
  onCancelRename: () => void;
  onSaveRename: (personId: number | string) => void;
  onEditNameChange: (value: string) => void;
  onHidePerson?: (person: Person) => Promise<void> | void;
}

export type CategoryFilter = 'all' | 'favorites' | 'named' | 'unnamed';
export type SortMode = 'most_photos' | 'name_asc' | 'recently_added';
export type ViewMode = 'grid' | 'list' | 'cluster';

/**
 * DENSITY_GRID_CLASSES - Grid column layout per Settings → People density.
 */
const DENSITY_GRID_CLASSES: Record<PeopleDensity, string> = {
  compact: 'grid-cols-3 sm:grid-cols-4 md:grid-cols-5 lg:grid-cols-7 xl:grid-cols-8 gap-2.5',
  cozy: 'grid-cols-2 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6 gap-3.5',
  comfortable: 'grid-cols-1 sm:grid-cols-2 md:grid-cols-3 lg:grid-cols-4 xl:grid-cols-5 gap-5',
};

/**
 * isUnnamedPerson - True when the backend has not resolved a real identity name yet.
 */
const isUnnamedPerson = (person: Person) => {
  const name = person.name.trim();
  return (
    name === '' ||
    name === 'New Person' ||
    name.startsWith('Person #') ||
    name.startsWith('Cluster #')
  );
};

/**
 * PersonGrid - Prism Confirmed Identities & Face Triage Studio
 */
export const PersonGrid: React.FC<PersonGridProps> = ({
  people,
  isLoading,
  editingId,
  editName,
  onPersonClick,
  onRefresh,
  onStartRename,
  onCancelRename,
  onSaveRename,
  onEditNameChange,
  onHidePerson,
}) => {
  // People tab preferences from Settings → People
  const { minFaces, cardStyle, density, hideUnnamed, showCounts, defaultSort, hiddenPeople } =
    usePeopleSettingsStore();

  // State
  const [searchQuery, setSearchQuery] = useState('');
  const [categoryFilter, setCategoryFilter] = useState<CategoryFilter>('all');
  const [sortMode, setSortMode] = useState<SortMode>(defaultSort);
  const [isSortDropdownOpen, setIsSortDropdownOpen] = useState(false);
  const [viewMode, setViewMode] = useState<ViewMode>('grid');
  const [isTriageCollapsed, setIsTriageCollapsed] = useState(false);
  const [isScanning, setIsScanning] = useState(false);
  const [scanSummary, setScanSummary] = useState<string | null>(null);
  const [mergeSourcePerson, setMergeSourcePerson] = useState<Person | null>(null);
  const [isMerging, setIsMerging] = useState(false);
  const [skippedIds, setSkippedIds] = useState<number[]>([]);

  // Local favorites persistence
  const [favoriteIds, setFavoriteIds] = useState<Set<string>>(() => {
    try {
      const stored = localStorage.getItem('prism_favorite_people');
      return stored ? new Set(JSON.parse(stored)) : new Set();
    } catch {
      return new Set();
    }
  });

  const toggleFavorite = (personId: number | string) => {
    setFavoriteIds((prev) => {
      const next = new Set(prev);
      const key = String(personId);
      if (next.has(key)) {
        next.delete(key);
      } else {
        next.add(key);
      }
      try {
        localStorage.setItem('prism_favorite_people', JSON.stringify(Array.from(next)));
      } catch (e) {
        console.error('Failed to save favorite people', e);
      }
      return next;
    });
  };

  // Live face triage queue from the backend
  const { pendingFaces, fetchPendingFaces, submitFeedback } = useAllPendingFaces();

  // Order pending faces so skipped items rotate to the back of the queue,
  // and only show up to 5 cards at a time.
  const orderedPendingFaces = useMemo(() => {
    const candidateFaces = pendingFaces.filter((face) => face.person_id !== null);
    if (skippedIds.length === 0) return candidateFaces;
    const skippedOrder = new Map<number, number>();
    skippedIds.forEach((id, idx) => skippedOrder.set(id, idx));
    const unskipped = candidateFaces.filter((f) => !skippedOrder.has(f.id));
    const skipped = candidateFaces
      .filter((f) => skippedOrder.has(f.id))
      .sort((a, b) => (skippedOrder.get(a.id) ?? 0) - (skippedOrder.get(b.id) ?? 0));
    return [...unskipped, ...skipped];
  }, [pendingFaces, skippedIds]);

  const visiblePendingFaces = useMemo(
    () => orderedPendingFaces.slice(0, 5),
    [orderedPendingFaces]
  );

  const personAvatarMap = useMemo(() => {
    const map = new Map<number, string>();
    for (const p of people) {
      if (p.cover_face_thumbnail) {
        map.set(p.id, p.cover_face_thumbnail);
      }
    }
    return map;
  }, [people]);

  // Handle triage actions against the persisted pending_faces queue
  const handleConfirmTriage = async (pendingId: number) => {
    await submitFeedback(pendingId, 'same');
    setSkippedIds((prev) => prev.filter((id) => id !== pendingId));
    onRefresh();
  };

  const handleDismissTriage = async (pendingId: number) => {
    await submitFeedback(pendingId, 'reject');
    setSkippedIds((prev) => prev.filter((id) => id !== pendingId));
    onRefresh();
  };

  const handleSkipTriage = (pendingId: number) => {
    setSkippedIds((prev) => [...prev.filter((id) => id !== pendingId), pendingId]);
  };

  const handleConfirmMerge = async (targetPerson: Person) => {
    if (!mergeSourcePerson || mergeSourcePerson.id === targetPerson.id || isMerging) return;
    setIsMerging(true);
    try {
      const response = await fetch(`${API_BASE}/api/v1/people/merge`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          target_id: targetPerson.id,
          source_ids: [mergeSourcePerson.id],
        }),
      });
      if (response.ok) {
        setMergeSourcePerson(null);
        onRefresh();
        fetchPendingFaces();
      }
    } catch (err) {
      console.error('Failed to merge people', err);
    } finally {
      setIsMerging(false);
    }
  };

  const handleTriggerScan = async () => {
    if (isScanning) return;
    setIsScanning(true);
    setScanSummary(null);
    try {
      const res = await fetch(`${API_BASE}/api/v1/people/cluster`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
      });
      if (res.ok) {
        const data = await res.json();
        const queued = Number(data.photos_queued ?? 0);
        const created = Number(data.people_created ?? 0);
        const matched = Number(data.faces_matched ?? 0);
        const pending = Number(data.pending_created ?? 0);
        if (queued > 0) {
          setScanSummary(`Queued ${queued} photos`);
        } else if (created + matched + pending > 0) {
          setScanSummary(`${created} new · ${matched} matched`);
        } else {
          setScanSummary('Up to date');
        }
      } else {
        setScanSummary('Scan failed');
      }
    } catch (err) {
      console.error('Failed to trigger face clustering', err);
      setScanSummary('Scan failed');
    } finally {
      onRefresh();
      await fetchPendingFaces();
      setIsScanning(false);
    }
  };

  // Filter & Sort Logic
  const filteredAndSortedPeople = useMemo(() => {
    let result = [...people];

    // Search filter
    if (searchQuery.trim()) {
      const q = searchQuery.toLowerCase().trim();
      result = result.filter((p) => p.name.toLowerCase().includes(q));
    }

    // Category filter (derived from real backend people data)
    if (categoryFilter === 'favorites') {
      result = result.filter((p) => favoriteIds.has(String(p.uuid || p.id)) || p.is_favorite);
    } else if (categoryFilter === 'named') {
      result = result.filter((p) => !isUnnamedPerson(p));
    } else if (categoryFilter === 'unnamed') {
      result = result.filter((p) => isUnnamedPerson(p));
    }

    // Settings → People: minimum recognized faces + unnamed visibility + hidden people
    const hiddenSet = new Set(hiddenPeople.map((h) => h.id));
    result = result.filter((p) => {
      if (hiddenSet.has(String(p.uuid || p.id)) || hiddenSet.has(String(p.id))) {
        return false;
      }
      const appearances = (p.photo_count || 0) + (p.video_count || 0);
      return appearances >= minFaces && (!hideUnnamed || !isUnnamedPerson(p));
    });

    // Sorting
    result.sort((a, b) => {
      if (sortMode === 'most_photos') {
        return (b.photo_count || 0) - (a.photo_count || 0);
      }
      if (sortMode === 'name_asc') {
        return a.name.localeCompare(b.name);
      }
      if (sortMode === 'recently_added') {
        const idA = typeof a.id === 'number' ? a.id : 0;
        const idB = typeof b.id === 'number' ? b.id : 0;
        return idB - idA;
      }
      return 0;
    });

    return result;
  }, [people, searchQuery, categoryFilter, sortMode, favoriteIds, minFaces, hideUnnamed]);

  const sortLabel = useMemo(() => {
    switch (sortMode) {
      case 'most_photos':
        return 'Sort: Most Photos';
      case 'name_asc':
        return 'Sort: Name A-Z';
      case 'recently_added':
        return 'Sort: Recently Added';
    }
  }, [sortMode]);

  return (
    <div className="flex-1 w-full h-full flex flex-col bg-[#151312] overflow-y-auto px-4 md:px-8 py-6 select-none relative font-sans text-[#e7e1df]">
      {/* ── Atmospheric Ambient Canvas Backlights ── */}
      <div className="fixed inset-0 overflow-hidden pointer-events-none z-0">
        <div className="absolute -top-40 right-1/4 w-[500px] h-[500px] rounded-full bg-[#2c2928]/25 blur-[130px]" />
        <div className="absolute top-[35%] -left-32 w-[600px] h-[600px] rounded-full bg-[#373433]/20 blur-[140px]" />
      </div>

      <div className="max-w-7xl mx-auto w-full relative z-10 flex flex-col gap-6 pb-12">
        {/* ── 1. Sticky Action & Telemetry Bar ── */}
        <section className="sticky top-0 z-30 -mx-4 md:-mx-8 px-4 md:px-8 py-3 bg-[#151312]/90 backdrop-blur-2xl border-b border-white/[0.05] shadow-md transition-all">
          <div className="flex items-center justify-between gap-4 flex-wrap">
            {/* Title & Identified Telemetry */}
            <div className="flex items-center gap-3">
              <div className="flex items-baseline gap-2">
                <h1 className="font-serif text-2xl md:text-3xl text-[#e7e1df] tracking-tight leading-none font-normal">
                  People
                </h1>
                <div className="flex items-center gap-1.5 text-xs text-[#a8a29e] font-mono">
                  <span className="text-[#d0c4be]">{people.length} Identified</span>
                  <span className="text-[#998f8a] opacity-50">/</span>
                  <span className="px-2 py-0.5 rounded-full bg-[#c6c6c7]/10 text-[#c6c6c7] text-[11px] font-medium border border-white/[0.06]">
                    {pendingFaces.length} Pending Triage
                  </span>
                </div>
              </div>
            </div>

            {/* Controls: Search, Sort, View Modes, Scan Library */}
            <div className="flex items-center gap-2.5 flex-wrap ml-auto">
              {/* Search Bar */}
              <div className="relative w-44 sm:w-60">
                <Search
                  size={14}
                  className="absolute left-3 top-1/2 -translate-y-1/2 text-[#998f8a] pointer-events-none"
                />
                <input
                  type="text"
                  placeholder="Search people... ⌘K"
                  value={searchQuery}
                  onChange={(e) => setSearchQuery(e.target.value)}
                  className="w-full bg-[#100e0d] text-[#e7e1df] text-xs font-sans rounded-full pl-8 pr-3 py-1.5 border border-white/[0.08] focus:border-white/30 focus:bg-[#1d1b1a] outline-none transition-all placeholder:text-[#998f8a]"
                />
              </div>

              {/* Sort Selector Dropdown */}
              <div className="relative">
                <button
                  type="button"
                  onClick={() => setIsSortDropdownOpen((prev) => !prev)}
                  className="flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-[#1d1b1a] text-[#e7e1df] text-xs font-medium hover:bg-[#211f1e] border border-white/[0.08] transition-colors"
                >
                  <span className="text-[12px]">{sortLabel}</span>
                  <ChevronDown size={14} className="text-[#998f8a]" />
                </button>

                {isSortDropdownOpen && (
                  <>
                    <div
                      className="fixed inset-0 z-40"
                      onClick={() => setIsSortDropdownOpen(false)}
                    />
                    <div className="absolute right-0 mt-2 w-48 rounded-xl bg-[#2c2928] shadow-2xl p-1.5 z-50 border border-white/[0.08]">
                      <button
                        type="button"
                        onClick={() => {
                          setSortMode('most_photos');
                          setIsSortDropdownOpen(false);
                        }}
                        className={`w-full text-left px-3 py-1.5 rounded-lg text-xs transition-colors ${
                          sortMode === 'most_photos'
                            ? 'bg-[#373433] text-[#e7e1df] font-medium'
                            : 'text-[#d0c4be] hover:bg-[#373433]'
                        }`}
                      >
                        Most Photos
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          setSortMode('name_asc');
                          setIsSortDropdownOpen(false);
                        }}
                        className={`w-full text-left px-3 py-1.5 rounded-lg text-xs transition-colors ${
                          sortMode === 'name_asc'
                            ? 'bg-[#373433] text-[#e7e1df] font-medium'
                            : 'text-[#d0c4be] hover:bg-[#373433]'
                        }`}
                      >
                        Name A-Z
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          setSortMode('recently_added');
                          setIsSortDropdownOpen(false);
                        }}
                        className={`w-full text-left px-3 py-1.5 rounded-lg text-xs transition-colors ${
                          sortMode === 'recently_added'
                            ? 'bg-[#373433] text-[#e7e1df] font-medium'
                            : 'text-[#d0c4be] hover:bg-[#373433]'
                        }`}
                      >
                        Recently Added
                      </button>
                    </div>
                  </>
                )}
              </div>

              {/* View Mode Switcher */}
              <div className="flex items-center p-0.5 rounded-full bg-[#100e0d] border border-white/[0.08]">
                <button
                  type="button"
                  onClick={() => setViewMode('grid')}
                  className={`p-1.5 rounded-full transition-colors ${
                    viewMode === 'grid'
                      ? 'bg-[#2c2928] text-[#e7e1df]'
                      : 'text-[#998f8a] hover:text-[#e7e1df]'
                  }`}
                  title="Grid View"
                >
                  <LayoutGrid size={14} />
                </button>
                <button
                  type="button"
                  onClick={() => setViewMode('list')}
                  className={`p-1.5 rounded-full transition-colors ${
                    viewMode === 'list'
                      ? 'bg-[#2c2928] text-[#e7e1df]'
                      : 'text-[#998f8a] hover:text-[#e7e1df]'
                  }`}
                  title="List View"
                >
                  <List size={14} />
                </button>
                <button
                  type="button"
                  onClick={() => setViewMode('cluster')}
                  className={`p-1.5 rounded-full transition-colors ${
                    viewMode === 'cluster'
                      ? 'bg-[#2c2928] text-[#e7e1df]'
                      : 'text-[#998f8a] hover:text-[#e7e1df]'
                  }`}
                  title="Cluster Topology"
                >
                  <Network size={14} />
                </button>
              </div>

              {/* Scan Library Action */}
              <button
                type="button"
                onClick={handleTriggerScan}
                disabled={isScanning || isLoading}
                className="flex items-center gap-1.5 px-3.5 py-1.5 rounded-full bg-[#c6c6c7] text-[#2f3131] hover:bg-[#e2e2e2] text-xs font-medium transition-all shadow-sm group disabled:opacity-50 cursor-pointer"
              >
                <Radio
                  size={14}
                  className={`transition-transform duration-700 ${
                    isScanning ? 'animate-spin text-[#151312]' : 'group-hover:rotate-180'
                  }`}
                />
                <span className="leading-none text-[12px] font-medium">Scan Library</span>
                <span className="text-[9px] opacity-75 font-mono px-1 py-0.5 rounded bg-black/10 leading-none">
                  {isScanning ? 'Scanning...' : (scanSummary ?? 'Idle')}
                </span>
              </button>
            </div>
          </div>
        </section>

        {/* ── 2. Main Section: Confirmed People Grid ── */}
        <section className="flex flex-col gap-4">
          {/* Sub-Header & Category Filter Rail */}
          <div className="flex flex-col lg:flex-row lg:items-center justify-between gap-3">
            <div className="flex items-center gap-2.5">
              <h2 className="font-serif text-xl md:text-2xl text-[#e7e1df] tracking-tight font-normal">
                Confirmed Identities
              </h2>
              <span className="px-2.5 py-0.5 rounded-full bg-[#211f1e] text-[#a8a29e] text-xs font-mono border border-white/[0.04]">
                {filteredAndSortedPeople.length} People
              </span>
            </div>

            {/* Filter Tabs */}
            <div className="flex items-center gap-1.5 overflow-x-auto pb-1 sm:pb-0 scrollbar-none">
              {(
                [
                  { id: 'all', label: 'All' },
                  { id: 'favorites', label: 'Favorites ⭐' },
                  { id: 'named', label: 'Named' },
                  { id: 'unnamed', label: 'Unnamed' },
                ] as const
              ).map((tab) => (
                <button
                  key={tab.id}
                  type="button"
                  onClick={() => setCategoryFilter(tab.id)}
                  className={`px-3 py-1 rounded-full text-xs font-medium transition-all shrink-0 cursor-pointer ${
                    categoryFilter === tab.id
                      ? 'bg-[#2c2928] text-[#e7e1df] shadow-sm border border-white/[0.08]'
                      : 'bg-[#1d1b1a] text-[#998f8a] hover:text-[#e7e1df] hover:bg-[#211f1e] border border-transparent'
                  }`}
                >
                  {tab.label}
                </button>
              ))}
            </div>
          </div>

          {/* Merge Mode Banner */}
          {mergeSourcePerson && (
            <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-2.5 rounded-xl bg-[#24201d] border border-[#c6c6c7]/25 text-xs text-[#e7e1df]">
              <div className="flex items-center gap-2">
                <Layers size={15} className="text-[#c6c6c7] shrink-0" />
                <span>
                  Merging <strong className="font-serif text-sm">{mergeSourcePerson.name}</strong> — click the person you want to merge into.
                </span>
              </div>
              <button
                type="button"
                onClick={() => setMergeSourcePerson(null)}
                disabled={isMerging}
                className="px-3 py-1 rounded-full bg-[#1d1b1a] hover:bg-[#2c2928] text-[#a8a29e] hover:text-[#e7e1df] border border-white/[0.08] transition-colors cursor-pointer"
              >
                Cancel
              </button>
            </div>
          )}

          {/* Grid Render */}
          {isLoading && people.length === 0 ? (
            <div className="py-20 flex flex-col items-center justify-center">
              <div className="w-10 h-10 border-2 border-white/20 border-t-[#c6c6c7] rounded-full animate-spin mb-4" />
              <p className="text-xs font-mono text-[#998f8a]">Detecting and clustering faces...</p>
            </div>
          ) : filteredAndSortedPeople.length === 0 ? (
            <div className="py-16 text-center text-[#998f8a] text-xs font-mono bg-[#100e0d] border border-white/[0.04] rounded-2xl p-8">
              No identities matching "{searchQuery}" under {categoryFilter}
            </div>
          ) : (
            <div className={`grid ${DENSITY_GRID_CLASSES[density]}`}>
              <AnimatePresence>
                {filteredAndSortedPeople.map((person) => {
                  const personKey = person.uuid || person.id;
                  const isEdit = editingId === person.id || (person.uuid && editingId === person.uuid);
                  const isFav = favoriteIds.has(String(personKey)) || Boolean(person.is_favorite);

                  return (
                    <PersonCard
                      key={personKey}
                      person={person}
                      isEditing={Boolean(isEdit)}
                      editName={isEdit ? editName : ''}
                      isFavorite={isFav}
                      variant={cardStyle}
                      showCounts={showCounts}
                      onToggleFavorite={toggleFavorite}
                      onClick={() => {
                        if (mergeSourcePerson) {
                          if (mergeSourcePerson.id !== person.id) {
                            void handleConfirmMerge(person);
                          }
                        } else {
                          onPersonClick(person);
                        }
                      }}
                      onStartRename={(e) => {
                        e.stopPropagation();
                        onStartRename(person);
                      }}
                      onCancelRename={(e) => {
                        e.stopPropagation();
                        onCancelRename();
                      }}
                      onSaveRename={(e) => {
                        e.stopPropagation();
                        onSaveRename(personKey);
                      }}
                      onEditNameChange={onEditNameChange}
                      onMerge={(p) => {
                        setMergeSourcePerson(p);
                      }}
                      onSetCover={(p) => {
                        console.log('Set cover requested for', p.name);
                      }}
                      onHide={(p) => {
                        void onHidePerson?.(p);
                      }}
                    />
                  );
                })}
              </AnimatePresence>
            </div>
          )}
        </section>

        {/* ── 3. Pending Face Clusters: Requires Confirmation (Triage Section) ── */}
        {visiblePendingFaces.length > 0 && (
          <section className="flex flex-col gap-3 p-5 rounded-2xl bg-[#100e0d] border border-white/[0.05] shadow-xl relative overflow-hidden mt-4">
            {/* Ambient light bloom inside card */}
            <div className="absolute -top-24 right-1/3 w-80 h-40 bg-[#2c2928]/30 rounded-full blur-[80px] pointer-events-none" />

            {/* Triage Header Bar */}
            <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3 z-10">
              <div className="flex flex-col">
                <div className="flex items-center gap-2 flex-wrap">
                  <h2 className="font-serif text-lg md:text-xl text-[#e7e1df] tracking-tight font-normal">
                    Pending Face Clusters
                  </h2>
                  <span className="px-2 py-0.5 rounded-full bg-[#c6c6c7]/10 text-[#c6c6c7] text-[11px] font-mono border border-white/[0.06]">
                    {orderedPendingFaces.length} Pending Triage
                  </span>
                </div>
                <p className="text-xs text-[#a8a29e] mt-1 max-w-2xl leading-relaxed">
                  Compare the detected face on the left with the person’s DP on the right.
                </p>
              </div>

              {/* Collapse / Expand Toggle */}
              <div className="flex items-center gap-2 self-start sm:self-auto shrink-0">
                <button
                  type="button"
                  onClick={() => setIsTriageCollapsed((prev) => !prev)}
                  className="flex items-center gap-1 px-2.5 py-1 rounded-full bg-[#1d1b1a] hover:bg-[#211f1e] text-[#a8a29e] hover:text-[#e7e1df] text-xs font-medium transition-colors border border-white/[0.06] cursor-pointer"
                >
                  <ChevronDown
                    size={14}
                    className={`transition-transform duration-200 ${
                      isTriageCollapsed ? '-rotate-90' : ''
                    }`}
                  />
                  <span>{isTriageCollapsed ? 'Expand' : 'Collapse'}</span>
                </button>
              </div>
            </div>

            {/* Collapsible 5-Card Comparison Grid */}
            {!isTriageCollapsed && (
              <div className="z-10 pt-2 grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-5 gap-3.5">
                <AnimatePresence mode="popLayout">
                  {visiblePendingFaces.map((card) => {
                    const personDp =
                      card.person_avatar ||
                      (card.person_id !== null ? personAvatarMap.get(card.person_id) : undefined);

                    return (
                      <motion.div
                        key={card.id}
                        layout
                        initial={{ opacity: 0, scale: 0.95 }}
                        animate={{ opacity: 1, scale: 1 }}
                        exit={{ opacity: 0, scale: 0.9 }}
                        className="flex flex-col p-2.5 rounded-xl bg-[#1d1b1a] border border-white/[0.06] hover:border-white/[0.12] transition-all"
                      >
                        {/* Side-by-Side Face vs Person DP */}
                        <div className="relative grid grid-cols-2 gap-1.5 w-full">
                          <div className="relative aspect-[3/4] rounded-lg overflow-hidden bg-[#2c2928] border border-white/[0.06]">
                            {card.thumbnail ? (
                              <img
                                src={resolveUrl(card.thumbnail)}
                                alt="Detected face"
                                className="w-full h-full object-cover"
                              />
                            ) : (
                              <div className="w-full h-full flex items-center justify-center text-[#998f8a]">
                                <UserPlus size={20} />
                              </div>
                            )}
                            <span className="absolute bottom-1.5 left-1.5 right-1.5 px-1.5 py-0.5 rounded-md bg-[#100e0d]/85 backdrop-blur-sm text-[10px] font-medium text-[#e7e1df] text-center truncate">
                              Detected
                            </span>
                          </div>

                          <div
                            className="absolute top-1/2 left-1/2 -translate-x-1/2 -translate-y-1/2 w-6 h-6 rounded-full bg-[#100e0d] border border-white/[0.14] text-[#a8a29e] flex items-center justify-center text-[11px] font-semibold z-10 shadow-md pointer-events-none"
                            aria-hidden="true"
                          >
                            ?
                          </div>

                          <div className="relative aspect-[3/4] rounded-lg overflow-hidden bg-[#2c2928] border border-white/[0.06]">
                            {personDp ? (
                              <img
                                src={resolveUrl(personDp)}
                                alt={card.candidate_name}
                                className="w-full h-full object-cover"
                              />
                            ) : (
                              <div className="w-full h-full flex items-center justify-center text-[#998f8a]">
                                <UserPlus size={20} />
                              </div>
                            )}
                            <span className="absolute bottom-1.5 left-1.5 right-1.5 px-1.5 py-0.5 rounded-md bg-[#100e0d]/85 backdrop-blur-sm text-[10px] font-medium text-[#e7e1df] text-center truncate">
                              {card.candidate_name}
                            </span>
                          </div>
                        </div>

                        {/* 3 Equal Round Action Buttons: Confirm (Green), Skip (White), Reject (Red) */}
                        <div className="flex items-center justify-center gap-3.5 mt-3 mb-0.5">
                          <button
                            type="button"
                            onClick={() => void handleConfirmTriage(card.id)}
                            className="w-10 h-10 rounded-full bg-[#22c55e] hover:bg-[#4ade80] text-[#052e16] flex items-center justify-center transition-transform hover:scale-105 active:scale-95 shadow-md cursor-pointer"
                            title={`Confirm — Same as ${card.candidate_name}`}
                            aria-label={`Confirm match with ${card.candidate_name}`}
                          >
                            <Check size={18} strokeWidth={2.6} />
                          </button>

                          <button
                            type="button"
                            onClick={() => handleSkipTriage(card.id)}
                            className="w-10 h-10 rounded-full bg-[#f5f5f4] hover:bg-white text-[#1c1917] flex items-center justify-center transition-transform hover:scale-105 active:scale-95 shadow-md cursor-pointer"
                            title="Skip — Show another face"
                            aria-label="Skip this face"
                          >
                            <SkipForward size={17} strokeWidth={2.2} />
                          </button>

                          <button
                            type="button"
                            onClick={() => void handleDismissTriage(card.id)}
                            className="w-10 h-10 rounded-full bg-[#ef4444] hover:bg-[#f87171] text-white flex items-center justify-center transition-transform hover:scale-105 active:scale-95 shadow-md cursor-pointer"
                            title={`Not ${card.candidate_name}`}
                            aria-label={`Reject match with ${card.candidate_name}`}
                          >
                            <X size={18} strokeWidth={2.5} />
                          </button>
                        </div>
                      </motion.div>
                    );
                  })}
                </AnimatePresence>
              </div>
            )}
          </section>
        )}
      </div>
    </div>
  );
};
