import { useState, useEffect, useCallback } from 'react';
import { API_BASE } from '../../../constants';
import { Album, SmartAlbum, Photo } from '../../../types';

interface UseAlbumsReturn {
  albums: (Album | SmartAlbum)[];
  selectedAlbum: Album | SmartAlbum | null;
  setSelectedAlbum: (album: Album | SmartAlbum | null) => void;
  albumPhotos: Photo[];
  isLoading: boolean;
  fetchAlbums: () => Promise<void>;
  fetchAlbumPhotos: (album: Album | SmartAlbum) => Promise<void>;
  renameAlbum: (album: Album, newName: string) => Promise<void>;
  createAlbum: (name: string) => Promise<Album | null>;
  deleteAlbum: (albumId: number) => Promise<boolean>;
  addPhotosToAlbum: (albumId: number, photoIds: number[]) => Promise<boolean>;
  removePhotosFromAlbum: (albumId: number, photoIds: number[]) => Promise<boolean>;
  setAlbumCover: (albumId: number, photoId: number) => Promise<boolean>;
}

/**
 * useAlbums - Hook managing albums state.
 */
export const useAlbums = (): UseAlbumsReturn => {
  const [albums, setAlbums] = useState<(Album | SmartAlbum)[]>([]);
  const [selectedAlbum, setSelectedAlbum] = useState<Album | SmartAlbum | null>(null);
  const [albumPhotos, setAlbumPhotos] = useState<Photo[]>([]);
  const [isLoading, setIsLoading] = useState(false);

  /**
   * fetchAlbums - Loads custom albums and live smart albums from the backend.
   */
  const fetchAlbums = useCallback(async () => {
    try {
      const [customRes, smartRes] = await Promise.all([
        fetch(`${API_BASE}/api/v1/albums/`),
        fetch(`${API_BASE}/api/v1/albums/smart`),
      ]);
      const customData = customRes.ok ? await customRes.json() : [];
      const smartData = smartRes.ok ? await smartRes.json() : [];
      const customAlbums: Album[] = Array.isArray(customData) ? customData : [];
      const smartAlbums: SmartAlbum[] = Array.isArray(smartData) ? smartData : [];
      setAlbums([...smartAlbums, ...customAlbums]);
    } catch (e) {
      console.error('Failed to fetch albums', e);
      setAlbums([]);
    }
  }, []);

  useEffect(() => {
    fetchAlbums();
  }, [fetchAlbums]);

  /**
   * fetchAlbumPhotos - Loads the photos that belong to an album or smart album.
   */
  const fetchAlbumPhotos = useCallback(async (album: Album | SmartAlbum) => {
    setIsLoading(true);
    setAlbumPhotos([]);
    try {
      let url: string;
      if (album.type === 'smart') {
        const smartType = album.smart_type || String(album.id);
        url = `${API_BASE}/api/v1/albums/smart/${encodeURIComponent(smartType)}/photos`;
      } else {
        url = `${API_BASE}/api/v1/albums/${album.id}/photos`;
      }
      const response = await fetch(url);
      const data = await response.json();
      const photos = data.photos || data;
      setAlbumPhotos(Array.isArray(photos) ? photos : []);
    } catch (e) {
      console.error('Failed to fetch album photos', e);
      setAlbumPhotos([]);
    } finally {
      setIsLoading(false);
    }
  }, []);

  /**
   * createAlbum - Performs create album.
   */
  const createAlbum = useCallback(async (name: string): Promise<Album | null> => {
    try {
      const response = await fetch(`${API_BASE}/api/v1/albums/`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ name })
      });
      if (response.ok) {
        const data = await response.json();
        fetchAlbums();
        return data;
      }
    } catch (e) {
      console.error('Failed to create album', e);
    }
    return null;
  }, [fetchAlbums]);

  /**
   * deleteAlbum - Performs delete album.
   */
  const deleteAlbum = useCallback(async (albumId: number): Promise<boolean> => {
    try {
      const response = await fetch(`${API_BASE}/api/v1/albums/${albumId}`, {
        method: 'DELETE'
      });
      if (response.ok) {
        fetchAlbums();
        if (selectedAlbum?.id === albumId) {
          setSelectedAlbum(null);
        }
        return true;
      }
    } catch (e) {
      console.error('Failed to delete album', e);
    }
    return false;
  }, [fetchAlbums, selectedAlbum]);

  /**
   * renameAlbum - Performs rename album.
   */
  const renameAlbum = useCallback(async (album: Album, newName: string) => {
    const id = album.id;
    if (!id) return;

    try {
      const endpoint = `${API_BASE}/api/v1/albums/${id}/rename`;
      const response = await fetch(endpoint, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ name: newName })
      });
      if (response.ok) {
        fetchAlbums();
        if (selectedAlbum?.id === id) {
          setSelectedAlbum(prev => prev ? { ...prev, name: newName } : null);
        }
      }
    } catch (e) {
      console.error('Failed to rename album', e);
    }
  }, [fetchAlbums, selectedAlbum]);

  /**
   * addPhotosToAlbum - Performs add photos to album.
   */
  const addPhotosToAlbum = useCallback(async (albumId: number, photoIds: number[]): Promise<boolean> => {
    try {
      const response = await fetch(`${API_BASE}/api/v1/albums/${albumId}/add-photos`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ photo_ids: photoIds })
      });
      if (response.ok) {
        fetchAlbums();
        return true;
      }
    } catch (e) {
      console.error('Failed to add photos to album', e);
    }
    return false;
  }, [fetchAlbums]);

  /**
   * removePhotosFromAlbum - Performs remove photos from album.
   */
  const removePhotosFromAlbum = useCallback(async (albumId: number, photoIds: number[]): Promise<boolean> => {
    try {
      const response = await fetch(`${API_BASE}/api/v1/albums/${albumId}/remove-photos`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ photo_ids: photoIds })
      });
      if (response.ok) {
        fetchAlbums();
        if (selectedAlbum?.id === albumId) {
          setAlbumPhotos(prev => prev.filter(p => !photoIds.includes(Number(p.id))));
        }
        return true;
      }
    } catch (e) {
      console.error('Failed to remove photos from album', e);
    }
    return false;
  }, [fetchAlbums, selectedAlbum]);

  /**
   * setAlbumCover - Performs set album cover.
   */
  const setAlbumCover = useCallback(async (albumId: number, photoId: number): Promise<boolean> => {
    try {
      const response = await fetch(`${API_BASE}/api/v1/albums/${albumId}/set-cover`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ photo_id: photoId })
      });
      if (response.ok) {
        fetchAlbums();
        return true;
      }
    } catch (e) {
      console.error('Failed to set album cover', e);
    }
    return false;
  }, [fetchAlbums]);

  return {
    albums,
    selectedAlbum,
    setSelectedAlbum,
    albumPhotos,
    isLoading,
    fetchAlbums,
    fetchAlbumPhotos,
    renameAlbum,
    createAlbum,
    deleteAlbum,
    addPhotosToAlbum,
    removePhotosFromAlbum,
    setAlbumCover
  };
};
