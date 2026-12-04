import React, { Dispatch, SetStateAction } from 'react';
import { PhotoGrid } from '../PhotoGrid';
import { Photo, ViewMode, SearchFilters, SortMode, Album, SmartAlbum } from '../../types';
import { ImportProgressStatus } from '../PhotoGrid/types';
import { NotFound } from '../wrappers/NotFound';

/**
 * ExploreView - Renders explore view.
 */
const ExploreView = React.lazy(() => import('../explore/ExploreView').then(m => ({ default: m.ExploreView })));
/**
 * AlbumsView - Renders albums view.
 */
const AlbumsView = React.lazy(() => import('../albums').then(m => ({ default: m.AlbumsView })));
/**
 * PeopleView - Renders people view.
 */
const PeopleView = React.lazy(() => import('../PeopleView/index').then(m => ({ default: m.PeopleView })));
/**
 * UtilitiesView - Renders utilities view.
 */
const UtilitiesView = React.lazy(() => import('../utilities/UtilitiesView').then(m => ({ default: m.UtilitiesView })));
/**
 * SettingsView - Renders settings view.
 */
const SettingsView = React.lazy(() => import('../settings/SettingsView').then(m => ({ default: m.SettingsView })));
/**
 * MapView - Renders map view.
 */
const MapView = React.lazy(() => import('../MapView').then(m => ({ default: m.MapView })));
/**
 * LockedViewAuth - Renders locked view auth.
 */
const LockedViewAuth = React.lazy(() => import('../LockedViewAuth/index').then(m => ({ default: m.LockedViewAuth })));
/**
 * LockedFolderView - Renders locked folder view.
 */
const LockedFolderView = React.lazy(() => import('../LockedViewAuth/LockedFolderView').then(m => ({ default: m.LockedFolderView })));
/**
 * AgentView - Renders agent view.
 */
const AgentView = React.lazy(() => import('../AgentView/AgentView').then(m => ({ default: m.AgentView })));
/**
 * MediaGraphView - Renders media graph view (media-graph M3, spec §4.1).
 */
const MediaGraphView = React.lazy(() => import('../MediaGraph/index').then(m => ({ default: m.MediaGraphView })));
/**
 * ProjectsDashboard - Renders projects dashboard.
 */
const ProjectsDashboard = React.lazy(() => import('../projects/ProjectsDashboard').then(m => ({ default: m.ProjectsDashboard })));
/**
 * TrashView - Renders trash view.
 */
const TrashView = React.lazy(() => import('../TrashView/TrashView').then(m => ({ default: m.TrashView })));
/**
 * ImageToolboxView - Renders image toolbox view.
 */
const ImageToolboxView = React.lazy(() => import('../ImageToolbox/ImageToolboxView').then(m => ({ default: m.ImageToolboxView })));
/**
 * DashboardView - Renders dashboard (activity center, hardware telemetry, pipeline).
 */
const DashboardView = React.lazy(() => import('../dashboard/DashboardView').then(m => ({ default: m.DashboardView })));

/**
 * GRID_VIEWS - Views rendered by PhotoGrid when no dedicated view matches.
 * Any other route is treated as a 404.
 */
const GRID_VIEWS: ReadonlySet<ViewMode> = new Set<ViewMode>(['gallery', 'favorites', 'sharing']);

interface MainContentProps {
  currentView: ViewMode;
  photos: Photo[];
  isLoading?: boolean;
  isStatusLoading?: boolean;
  selectedIds: Set<string>;
  isLockedAuthenticated: boolean;
  scrollRef: React.RefObject<HTMLDivElement | null> | React.MutableRefObject<HTMLDivElement | null>;
  onPhotoClick: (photo: Photo | null) => void;
  onToggleSelection: (id: string) => void;
  onToggleGroupSelection: (ids: string[]) => void;
  onAuthenticate: () => void;
  onLockSession: () => void;
  onPhotosLoaded: (photos: Photo[] | null) => void;
  onScroll: () => void;
  onSearch?: (filters: SearchFilters | null) => void;
  onUpload?: (photos: Photo[]) => void;
  onImportProgress?: (status: ImportProgressStatus) => void;
  sortMode?: SortMode;
  onSortChange?: (mode: SortMode) => void;
  onUpdatePhotos?: Dispatch<SetStateAction<Photo[]>>;
  onPhotoLocationUpdate?: (photoId: string | number, next: Partial<Photo>) => void;
  onBulkFavorite?: (ids?: Set<string>) => Promise<void>;
  onBulkDelete?: (selectedIds: Set<string>) => Promise<void>;
  onBulkLockToggle?: (selectedIds: Set<string>) => Promise<void>;
  onResetSuccess?: () => void;
  onShareAlbum?: (album: Album | SmartAlbum) => void;
  onNavigate?: (v: ViewMode) => void;
}

/**
 * MainContent - Renders main content.
 */
export const MainContent = React.memo(function MainContent({
  currentView,
  photos,
  isLoading,
  isStatusLoading,
  selectedIds,
  isLockedAuthenticated,
  scrollRef,
  onPhotoClick,
  onToggleSelection,
  onToggleGroupSelection,
  onAuthenticate,
  onLockSession,
  onPhotosLoaded,
  onScroll,
  onSearch,
  onUpload,
  onImportProgress,
  sortMode,
  onSortChange,
  onUpdatePhotos,
  onPhotoLocationUpdate,
  onBulkFavorite,
  onBulkDelete,
  onBulkLockToggle,
  onResetSuccess,
  onShareAlbum,
  onNavigate,
}: MainContentProps) {
  /**
   * renderContent - Performs render content.
   */
  const renderContent = () => {
    switch (currentView) {
      case 'explore':
        return <ExploreView onNavigate={onNavigate} />;
      case 'agent':
        return <AgentView onPhotoClick={onPhotoClick} />;
      case 'mediaGraph':
        return <MediaGraphView />;
      case 'albums':
        return (
          <AlbumsView 
            onPhotoClick={onPhotoClick} 
            selectedIds={selectedIds}
            onToggleSelection={onToggleSelection}
            onToggleGroupSelection={onToggleGroupSelection}
            onShareAlbum={onShareAlbum}
          />
        );
      case 'people':
        return <PeopleView onPhotoClick={onPhotoClick} onPhotosLoaded={onPhotosLoaded} />;
      case 'projects':
        return <ProjectsDashboard />;
      case 'map':
        return (
          <MapView
            photos={photos}
            onPhotoClick={onPhotoClick}
            onPhotoLocationUpdate={onPhotoLocationUpdate}
          />
        );
      case 'settings':
        return <SettingsView />;
      case 'utilities':
        return (
          <UtilitiesView 
            onResetSuccess={onResetSuccess}
          />
        );
      case 'appearance':
        return <SettingsView initialTab="appearance" />;
      case 'locked':
        if (!isLockedAuthenticated) {
          return <LockedViewAuth onAuthenticate={onAuthenticate} />;
        }
        return (
          <LockedFolderView
            photos={photos}
            selectedIds={selectedIds}
            onPhotoClick={onPhotoClick}
            onToggleSelection={onToggleSelection}
            onToggleGroupSelection={onToggleGroupSelection}
            onLockSession={onLockSession}
            scrollParentRef={scrollRef}
          />
        );
      case 'trash':
        return (
          <TrashView
            photos={photos}
            selectedIds={selectedIds}
            onPhotoClick={onPhotoClick}
            onToggleSelection={onToggleSelection}
            onToggleGroupSelection={onToggleGroupSelection}
            onUpdatePhotos={onUpdatePhotos}
          />
        );
      case 'toolbox':
        return (
          <ImageToolboxView
            photos={photos}
            onPhotoClick={onPhotoClick}
          />
        );
      case 'dashboard':
        return <DashboardView onNavigate={onNavigate} />;
      default:
        if (!GRID_VIEWS.has(currentView)) {
          return (
            <div className="flex min-h-full items-center justify-center">
              <NotFound
                onSearch={(query) => {
                  onNavigate?.('gallery');
                  onSearch?.({ query });
                }}
              />
            </div>
          );
        }
        return (
          <PhotoGrid
            photos={photos}
            isLoading={isLoading || isStatusLoading}
            currentView={currentView}
            onPhotoClick={onPhotoClick}
            selectedIds={selectedIds}
            onToggleSelection={onToggleSelection}
            onToggleGroupSelection={onToggleGroupSelection}
            scrollParentRef={scrollRef}
            onSearch={onSearch}
            onUpdatePhotos={onUpdatePhotos}
            onBulkFavorite={onBulkFavorite}
            onBulkDelete={onBulkDelete}
            onBulkLockToggle={onBulkLockToggle}
          />
        );
    }
  };

  return (
    <div
      ref={scrollRef as React.LegacyRef<HTMLDivElement>}
      onScroll={onScroll}
      className={`flex-1 scroll-smooth custom-scrollbar relative bg-[#151312] ${
        (currentView === 'agent' || currentView === 'mediaGraph' || currentView === 'map') ? 'overflow-hidden h-full' : 'overflow-y-auto'
      }`}
    >
      <React.Suspense fallback={null}>
        {renderContent()}
      </React.Suspense>
    </div>
  );
});
