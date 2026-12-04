import { useCallback, useState } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import { ViewMode, SearchFilters, SortMode } from '../../types';

/**
 * useFilters - Hook managing filters.
 */
export function useFilters() {
  const location = useLocation();
  const navigate = useNavigate();

  const currentView = (location.pathname.split('/')[1] || 'gallery') as ViewMode;

  /**
   * setCurrentView - Performs set current view.
   * Stable identity: this is passed through `handleViewChange` into
   * `React.memo`'d MainContent, so recreating it each render would defeat the
   * memo and re-render the whole shell on every App state change.
   */
  const setCurrentView = useCallback((v: ViewMode, onClearContext?: () => void) => {
    navigate(`/${v === 'gallery' ? '' : v}`);
    onClearContext?.();
  }, [navigate]);

  const [activeFilters, setActiveFilters] = useState<SearchFilters | null>(null);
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
