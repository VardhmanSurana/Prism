import { useState, useEffect, useCallback, useRef } from 'react';
import { Photo, RawPhoto, SearchFilters, normalizePhoto } from '../types';
import { API_BASE } from '../constants';
import { apiClient } from '@/services/apiClient';
import { eventService } from '../services/EventService';
import { useSyncStore, normalizeSyncStatus, RawSyncStatus } from '../store/syncStore';

const PAGE_SIZE = 200;
const AUTO_FETCH_LIMIT = 10000;

/**
 * usePhotos - Hook managing photos.
 *
 * When `filters.query` is set, the text search is delegated to the backend
 * (`?search=`), which matches the whole library through the FTS5 trigram
 * index — not just the pages already loaded by the infinite scroll.
 */
export function usePhotos(filters: SearchFilters | null = null) {
  const [photos, setPhotos] = useState<Photo[]>(() => []);
  const [isLoading, setIsLoading] = useState(true);
  const [isStatusLoading, setIsStatusLoading] = useState(true);
  const offsetRef = useRef(0);
  const hasMoreRef = useRef(true);
  const fetchingRef = useRef(false);
  // Monotonic generation: bumped on every reset. Responses from an older
  // generation are discarded so an SSE-triggered refresh cannot be clobbered
  // by a slower in-flight pagination request (or a burst of resets).
  const generationRef = useRef(0);
  const abortRef = useRef<AbortController | null>(null);
  // Latest filters for every caller (scroll pagination, SSE refreshes).
  // Synced in an effect rather than during render; this effect is declared
  // before the fetch effect below, so a filter change is visible to it.
  const filtersRef = useRef(filters);
  useEffect(() => {
    filtersRef.current = filters;
  });
  /**
   * setSyncStatus - Performs set sync status.
   */
  const setSyncStatus = useSyncStore((s) => s.setSyncStatus);

  /**
   * fetchPhotos - Retrieves fetch photos.
   */
  const fetchPhotos = useCallback(async (reset = false) => {
    if (!reset && (fetchingRef.current || !hasMoreRef.current)) return;

    if (reset) {
      generationRef.current += 1;
      // Drop any in-flight request; its response belongs to an older page set.
      abortRef.current?.abort();
    }
    const generation = generationRef.current;

    const controller = new AbortController();
    abortRef.current = controller;

    fetchingRef.current = true;
    setIsLoading(true);
    let shouldAutoFetchMore = false;
    try {
      const currentOffset = reset ? 0 : offsetRef.current;
      const term = filtersRef.current?.query?.trim();
      // An active query goes through the fused endpoint so results include
      // semantic (SigLIP embedding) matches, not just FTS text hits.
      const rawRows: RawPhoto[] = term
        ? (
            await apiClient.get<{ results: RawPhoto[] }>(
              `/api/v1/utilities/search/fused?q=${encodeURIComponent(term)}&limit=${PAGE_SIZE}&offset=${currentOffset}`,
              { signal: controller.signal },
            )
          ).results ?? []
        : await apiClient.get<RawPhoto[]>(
            `/api/v1/photos/?limit=${PAGE_SIZE}&offset=${currentOffset}`,
            { signal: controller.signal },
          );

      if (generation !== generationRef.current || controller.signal.aborted) return;

      const normalizedData = rawRows.map(normalizePhoto);
      
      if (normalizedData.length < PAGE_SIZE) hasMoreRef.current = false;
      else hasMoreRef.current = true;

      const nextOffset = currentOffset + PAGE_SIZE;
      if (!term && hasMoreRef.current && nextOffset < AUTO_FETCH_LIMIT) {
        shouldAutoFetchMore = true;
      }
      
      if (reset) {
        setPhotos(normalizedData);
        offsetRef.current = PAGE_SIZE;
      } else {
        setPhotos(prev => {
          /**
           * existingIds - Performs existing ids.
           */
          const existingIds = new Set(prev.map(p => p.id));
          /**
           * newPhotos - Performs new photos.
           */
          const newPhotos = normalizedData.filter(p => !existingIds.has(p.id));
          return [...prev, ...newPhotos];
        });
        offsetRef.current = nextOffset;
      }
    } catch (e) {
      if (generation !== generationRef.current || controller.signal.aborted) return;
      console.error('Failed to fetch photos', e);
    } finally {
      if (generation === generationRef.current) {
        setIsLoading(false);
        fetchingRef.current = false;
        if (shouldAutoFetchMore && !controller.signal.aborted) {
          void fetchPhotos(false);
        }
      }
    }
  }, []);

  // Connect/disconnect and subscribe to SSE events once on mount
  useEffect(() => {
    eventService.connect();

    // Fetch initial status via REST API (fallback if SSE hasn't pushed yet)
    /**
     * fetchInitialStatus - Retrieves fetch initial status.
     */
    const fetchInitialStatus = async () => {
      try {
        const data: any = await apiClient.get(`/api/v1/utilities/diagnostics`);
        if (data.sync_status) {
          setSyncStatus(normalizeSyncStatus(data.sync_status as RawSyncStatus));
        }
      } catch (e) {
        console.error('Failed to fetch initial sync status', e);
      } finally {
        setIsStatusLoading(false);
      }
    };
    fetchInitialStatus();
    
    /**
     * unsubStatus - Performs unsub status.
     */
    const unsubStatus = eventService.subscribe('status', (data) => {
      setSyncStatus(normalizeSyncStatus(data.data as RawSyncStatus));
    });

    /**
     * unsubNewPhoto - Performs unsub new photo.
     */
    const unsubNewPhoto = eventService.subscribe('new_photo', (data) => {
      const rawPhoto = data.photo as RawPhoto;
      setPhotos(prev => {
        if (prev.find(p => p.id === rawPhoto.id)) return prev;
        return [normalizePhoto(rawPhoto), ...prev];
      });
    });

    /**
     * unsubTrash - Performs unsub trash.
     */
    const unsubTrash = eventService.subscribe('photo_trashed', (data) => {
      // Local emits pass a numeric id, the backend a uuid string; compare as
      // strings against both keys so trashed photos leave the grid either way.
      setPhotos(prev =>
        prev.filter(p => String(p.id) !== String(data.photoId) && String(p.uuid) !== String(data.photoId)),
      );
    });

    /**
     * unsubUpdate - Performs unsub update.
     */
    const unsubUpdate = eventService.subscribe('photo_updated', (data) => {
      const rawPhoto = data.photo as RawPhoto;
      if (rawPhoto) {
        const updated = normalizePhoto(rawPhoto);
        setPhotos(prev => prev.map(p => {
          if (String(p.id) === String(updated.id)) {
            return {
              ...p,
              ...updated,
              url: `${updated.url || `/api/v1/photos/${updated.id}/thumbnail`}?h=${Date.now()}`
            };
          }
          return p;
        }));
      } else {
        fetchPhotos(true);
      }
    });

    // Re-fetch all photos when SSE reconnects (backend restart recovery)
    /**
     * unsubReconnect - Performs unsub reconnect.
     */
    const unsubReconnect = eventService.subscribe('reconnected', () => {
      fetchPhotos(true);
    });

    return () => {
      unsubStatus();
      unsubNewPhoto();
      unsubTrash();
      unsubUpdate();
      unsubReconnect();
      eventService.disconnect();
    };
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Fetch on mount and refetch (reset) whenever the active query changes —
  // stable fetchPhotos identity means no ref guard needed.
  const filterKey = filters?.query?.trim() ?? '';
  useEffect(() => {
    fetchPhotos(true);
  }, [fetchPhotos, filterKey]);

  return { 
    photos, 
    setPhotos, 
    fetchPhotos, 
    isLoading,
    isStatusLoading
  };
}
