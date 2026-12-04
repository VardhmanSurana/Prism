import React, { useEffect, useRef } from 'react';
import L from 'leaflet';
import 'leaflet.markercluster';
import { Photo } from '../../../types';
import { resolveUrl } from '../../../constants';
import { useMap } from 'react-leaflet';

interface PhotoMarkersProps {
  geoPhotos: Photo[];
  onPhotoClick: (photo: Photo) => void;
  editMode?: boolean;
  savingPhotoIds?: Set<string>;
  onPhotoLocationChange?: (photo: Photo, coords: { latitude: number; longitude: number }) => Promise<void>;
}

/**
 * formatPopupLocation - Formats format popup location.
 */
function formatPopupLocation(photo: Photo, editMode: boolean, isSaving: boolean) {
  if (isSaving) return 'Saving location...';
  if (editMode) return 'Drag to update this photo location';
  return photo.location || photo.filename || '';
}

/**
 * buildPopupHtml - Builds the Leaflet popup markup for a photo marker.
 */
function buildPopupHtml(photo: Photo, editMode: boolean, isSaving: boolean) {
  // Use thumbnail for popup preview (not full-size) — avoids loading heavy images
  const popupThumbUrl = resolveUrl(`/api/v1/photos/${photo.id}/thumbnail?size=400`);
  const dateStr = photo.date ? new Date(photo.date).toLocaleDateString(undefined, { dateStyle: 'medium' }) : '';
  const geoDetail = [photo.city, photo.country].filter(Boolean).join(', ');

  return `<div class="w-52 cursor-pointer p-0.5" data-photo-id="${photo.id}">
    <div class="relative aspect-[4/3] rounded-xl overflow-hidden mb-2 bg-[#151312] border border-white/10">
      <img src="${popupThumbUrl}" class="w-full h-full object-cover" loading="lazy" />
    </div>
    <div class="px-1 pb-1">
      <div class="flex items-center justify-between text-[10px] font-mono text-zinc-400 uppercase tracking-wider mb-0.5">
        <span>${dateStr}</span>
        ${photo.isFavorite ? '<span class="text-[#e5a93c]">★</span>' : ''}
      </div>
      <p class="text-sm font-serif font-medium text-white truncate">
        ${formatPopupLocation(photo, editMode, isSaving)}
      </p>
      ${geoDetail ? `<p class="text-[11px] font-mono text-zinc-400 truncate mt-0.5">${geoDetail}</p>` : ''}
    </div>
  </div>`;
}

/**
 * PhotoMarkers - Renders photo markers.
 */
export const PhotoMarkers: React.FC<PhotoMarkersProps> = React.memo(({
  geoPhotos,
  onPhotoClick,
  editMode = false,
  savingPhotoIds,
  onPhotoLocationChange,
}) => {
  const map = useMap();
  const groupRef = useRef<L.MarkerClusterGroup | null>(null);
  const markersRef = useRef<Map<string, { marker: L.Marker; photo: Photo }>>(new Map());
  const prevSavingIdsRef = useRef<Set<string>>(new Set());
  const savingIdsRef = useRef<Set<string>>(savingPhotoIds ?? new Set());

  // Keep the latest saving set available to the geometry effect without making
  // saves a dependency (which would recreate every marker/cluster).
  useEffect(() => {
    savingIdsRef.current = savingPhotoIds ?? new Set<string>();
  }, [savingPhotoIds]);

  useEffect(() => {
    const group = (L as any).markerClusterGroup({
      chunkedLoading: true,
      maxClusterRadius: 50,
      spiderfyOnMaxZoom: true,
      showCoverageOnHover: false,
      disableClusteringAtZoom: 18,
      animate: true,
      spiderfyDistanceMultiplier: 1.5,
      iconCreateFunction: function (cluster: any) {
        const count = cluster.getChildCount();
        return L.divIcon({
          html: `<div class="w-10 h-10 rounded-full bg-[#1d1b1a]/95 border-2 border-[#e5a93c] flex items-center justify-center text-[#f5f0ed] text-xs font-mono font-bold shadow-xl shadow-black/60">${count}</div>`,
          className: 'custom-cluster-icon',
          iconSize: [40, 40],
        });
      },
    });

    const markers: L.Marker[] = [];
    const markersById = new Map<string, { marker: L.Marker; photo: Photo }>();

    geoPhotos.forEach((photo) => {
      const originalLat = Number(photo.latitude);
      const originalLng = Number(photo.longitude);
      const isSaving = savingIdsRef.current.has(String(photo.id));
      const thumbUrl = resolveUrl(`/api/v1/photos/${photo.id}/thumbnail?size=96`);
      const marker = L.marker([originalLat, originalLng], {
        // Always draggable in edit mode so the saving overlay effect can toggle
        // it later without rebuilding the marker.
        draggable: editMode,
        icon: L.divIcon({
          className: 'custom-photo-marker',
          html: `
            <div class="relative w-10 h-10 rounded-xl border-2 ${editMode ? 'border-amber-400 ring-2 ring-amber-400/40' : 'border-white/80'} shadow-2xl overflow-hidden transform-gpu bg-[#151312] transition-transform duration-200">
              <img src="${thumbUrl}" class="w-full h-full object-cover" loading="lazy" decoding="async" />
            </div>
          `,
          iconSize: [40, 40],
          iconAnchor: [20, 40],
          popupAnchor: [0, -40],
        }),
      });

      marker.bindPopup(buildPopupHtml(photo, editMode, isSaving), { maxWidth: 220 });

      // Markers inside a cluster are added lazily; enforce the current saving
      // lock whenever this marker actually lands on the map.
      marker.on('add', () => {
        if (editMode && savingIdsRef.current.has(String(photo.id))) {
          marker.dragging?.disable();
        }
      });

      marker.on('popupopen', () => {
        const popupEl = marker.getPopup()?.getElement();
        if (!popupEl) return;
        const card = popupEl.querySelector('[data-photo-id]');
        if (card) {
          card.addEventListener('click', () => onPhotoClick(photo), { once: true });
        }
      });

      if (editMode && onPhotoLocationChange) {
        marker.on('dragend', async () => {
          const nextLatLng = marker.getLatLng();
          try {
            await onPhotoLocationChange(photo, {
              latitude: nextLatLng.lat,
              longitude: nextLatLng.lng,
            });
          } catch (error) {
            console.error('Failed to update photo location', error);
            marker.setLatLng([originalLat, originalLng]);
          }
        });
      }

      markers.push(marker);
      markersById.set(String(photo.id), { marker, photo });
    });

    group.addLayers(markers);
    map.addLayer(group);
    groupRef.current = group;
    markersRef.current = markersById;
    prevSavingIdsRef.current = new Set(savingIdsRef.current);

    return () => {
      try {
        if (map && (map as any)._leaflet_id) {
          map.closePopup();
          if (map.hasLayer(group)) {
            map.removeLayer(group);
          }
        }
        group.clearLayers();
      } catch (err) {
        console.warn('Error during marker cluster cleanup:', err);
      }
      groupRef.current = null;
      markersRef.current = new Map();
    };
  }, [editMode, geoPhotos, map, onPhotoClick, onPhotoLocationChange]);

  // Saving state only toggles draggable + popup copy on the affected markers;
  // it never tears down and rebuilds the cluster layer.
  useEffect(() => {
    const current = savingPhotoIds ?? new Set<string>();
    const previous = prevSavingIdsRef.current;
    let changed = false;

    markersRef.current.forEach(({ marker, photo }, id) => {
      const wasSaving = previous.has(id);
      const isSaving = current.has(id);
      if (wasSaving === isSaving) return;
      changed = true;
      if (editMode) {
        if (isSaving) {
          marker.dragging?.disable();
        } else {
          marker.dragging?.enable();
        }
      }
      marker.setPopupContent(buildPopupHtml(photo, editMode, isSaving));
    });

    if (changed) {
      prevSavingIdsRef.current = current;
    }
  }, [editMode, savingPhotoIds]);

  return null;
});

PhotoMarkers.displayName = 'PhotoMarkers';
