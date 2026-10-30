/**
 * ClusterActionsBar — media-graph M3, spec §4.4 (Intent §5/D10): the *only*
 * semantic surface for "do something with this cluster". It is a launcher,
 * not a selection model — every action routes through the identical call
 * sites the gallery/albums use (`useAlbums` + `AddToAlbumDialog`, and the
 * `?photo=` URL contract the Lightbox viewer mounts from).
 */
import React, { useCallback, useMemo, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { FolderPlus, Play, Share2 } from 'lucide-react';

import { ClusterSummary } from './types';
import { useMediaGraphStore } from '../../store/mediaGraphStore';
import { useAlbums } from '../albums/hooks/useAlbums';
import { AddToAlbumDialog } from '../albums/AddToAlbumDialog';
import { showToast } from '../../services/ToastService';

interface ClusterActionsBarProps {
  cluster: ClusterSummary;
  /** Only clusters whose graph is mounted carry full payloads. */
  active: boolean;
}

/**
 * ClusterActionsBar - Hover launcher for album/slideshow/share over one
 * cluster card.
 */
export const ClusterActionsBar: React.FC<ClusterActionsBarProps> = ({ cluster, active }) => {
  const photosById = useMediaGraphStore((s) => s.photosById);
  const [, setSearchParams] = useSearchParams();
  const [dialogOpen, setDialogOpen] = useState(false);
  const { albums, createAlbum, addPhotosToAlbum } = useAlbums();

  // Cluster's known photos: seeds (hydrated from result chunks). Expanded
  // photo nodes land here too through the graph cluster's node payloads.
  const photos = useMemo(() => {
    if (!active) return [];
    return cluster.seedIds
      .map((id) => photosById[String(id)])
      .filter(Boolean);
  }, [cluster, active, photosById]);

  const handleCreateAlbum = useCallback(
    async (name: string) => {
      const album = await createAlbum(name);
      if (!album || photos.length === 0) return;
      const ok = await addPhotosToAlbum(album.id as number, photos.map((p) => Number(p.id)));
      if (ok) showToast(`Added ${photos.length} photos to “${name}”`, { variant: 'success' });
      setDialogOpen(false);
    },
    [createAlbum, addPhotosToAlbum, photos]
  );

  const handleSelectAlbum = useCallback(
    async (albumId: number) => {
      if (photos.length === 0) return;
      const ok = await addPhotosToAlbum(albumId, photos.map((p) => Number(p.id)));
      if (ok) showToast(`Added ${photos.length} photos`, { variant: 'success' });
      setDialogOpen(false);
    },
    [addPhotosToAlbum, photos]
  );

  const openSlideshow = useCallback(() => {
    const first = photos[0];
    if (!first) return;
    // Lightbox viewer contract: ?photo={id} in the session URL — the same
    // deep link the gallery-grade viewer mounts from (usePhotoSelection).
    setSearchParams({ photo: String(first.id) });
  }, [photos, setSearchParams]);

  const shareCluster = useCallback(() => {
    // Shares of ad-hoc selections route through albums in this app, so the
    // launcher opens the same Add-to-album dialog (D10: no new share model).
    setDialogOpen(true);
  }, []);

  return (
    <div
      className="absolute inset-x-2 bottom-2 hidden rounded-xl border border-white/10 bg-black/75 p-1.5 group-hover/scard:flex items-center justify-center gap-1.5"
      role="toolbar"
      aria-label={`Actions for cluster ${cluster.label}`}
    >
      <button
        type="button"
        onClick={() => setDialogOpen(true)}
        className="flex items-center gap-1 rounded-lg px-2 py-1 text-[10px] font-medium text-[#998f8a] hover:bg-white/10 hover:text-white transition-colors cursor-pointer"
      >
        <FolderPlus size={12} /> Album
      </button>
      <button
        type="button"
        onClick={openSlideshow}
        disabled={photos.length === 0}
        className="flex items-center gap-1 rounded-lg px-2 py-1 text-[10px] font-medium text-[#998f8a] hover:bg-white/10 hover:text-white transition-colors disabled:opacity-40 cursor-pointer"
      >
        <Play size={12} /> Slideshow
      </button>
      <button
        type="button"
        onClick={shareCluster}
        className="flex items-center gap-1 rounded-lg px-2 py-1 text-[10px] font-medium text-[#998f8a] hover:bg-white/10 hover:text-white transition-colors cursor-pointer"
      >
        <Share2 size={12} /> Share
      </button>

      <AddToAlbumDialog
        isOpen={dialogOpen}
        onClose={() => setDialogOpen(false)}
        albums={albums}
        onSelectAlbum={(albumId) => void handleSelectAlbum(albumId)}
        onCreateAlbum={(name) => void handleCreateAlbum(name)}
        selectedCount={photos.length}
      />
    </div>
  );
};
