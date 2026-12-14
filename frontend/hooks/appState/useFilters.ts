import { useCallback, useEffect, useRef, useState } from 'react';
import { useLocation, useNavigate, useSearchParams } from 'react-router-dom';
import { ViewMode, SearchFilters, SortMode } from '../../types';

/**
 * useFilters - Hook managing filters.
 */
export function useFilters() {
  const location = useLocation();
  const navigate = useNavigate();
  const [, setSearchParams] = useSearchParams();
  const pendingPathRef = useRef<string | null>(null);

  const currentView = (location.pathname.split('/')[1] || 'gallery') as ViewMode;

  useEffect(() => {
    pendingPathRef.current = null;
  }, [location.pathname]);

  /**
   * setCurrentView - Performs set current view.
   * Stable identity: this is passed through `handleViewChange` into
   * `React.memo`'d MainContent, so recreating it each render would defeat the
   * memo and re-render the whole shell on every App state change.
   */
  const setCurrentView = useCallback((v: ViewMode, onClearContext?: () => void) => {
    const nextPath = `/${v === 'gallery' ? '' : v}`;
    pendingPathRef.current = nextPath;
    setActiveFiltersState(null);
    navigate(nextPath);
    onClearContext?.();
  }, [navigate]);

  // The active text query lives in the URL (`?q=…`) so searches survive
  // refresh and can be shared as links.
  const [activeFilters, setActiveFiltersState] = useState<SearchFilters | null>(() => {
    const q = new URLSearchParams(location.search).get('q');
    return q ? { query: q } : null;
  });

  // Back/forward navigation changes the URL without going through
  // setActiveFilters — reconcile state so history traversal works.
  useEffect(() => {
    const q = new URLSearchParams(location.search).get('q');
    setActiveFiltersState((prev) => {
      const current = prev?.query?.trim() ?? null;
      if (q === current) return prev;
      return q ? { query: q } : null;
    });
  }, [location.search]);

  /**
   * setActiveFilters - Performs set active filters and mirrors the query into the URL.
   */
  const setActiveFilters = useCallback(
    (filters: SearchFilters | null) => {
      setActiveFiltersState(filters);
      const q = filters?.query?.trim();
      if (pendingPathRef.current !== null) {
        const search = q ? `?${new URLSearchParams({ q }).toString()}` : '';
        navigate(`${pendingPathRef.current}${search}`);
        return;
      }
      const current = new URLSearchParams(location.search);
      const params = new URLSearchParams(location.search);
      if (q) params.set('q', q);
      else params.delete('q');
      if (params.toString() !== current.toString()) {
        setSearchParams(params);
      }
    },
    [location.search, navigate, setSearchParams]
  );
  const [sortMode, setSortMode] = useState<SortMode>('newest');
  const [isChatOpen, setIsChatOpen] = useState(false);

  return {
    currentView,
    setCurrentView,
    activeFilters,
    setActiveFilters,
    sortMode,
    setSortMode,
    isChatOpen,
    setIsChatOpen
  };
}
