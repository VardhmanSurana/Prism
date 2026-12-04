import React, { useState, useEffect, useCallback } from 'react';
import { MapPin, Search, X, Plus, Minus, Loader2 } from 'lucide-react';
import { MapContainer, TileLayer, Marker, useMap, useMapEvents } from 'react-leaflet';
import L from 'leaflet';
import { API_BASE } from '@/constants';
import { MAP_STYLES, tileUrl } from '@/components/MapView/constants';

interface ChangeLocationModalProps {
  photoId: number | string;
  initialLat?: number | null;
  initialLng?: number | null;
  onClose: () => void;
  onSaved: () => void;
}

interface PlaceResult {
  place_id: number;
  display_name: string;
  lat: string;
  lon: string;
}

const PIN_ICON = L.divIcon({
  className: 'prism-location-pin',
  html: `
    <div style="transform: translate(-50%, -100%);">
      <svg width="28" height="28" viewBox="0 0 24 24" fill="none" xmlns="http://www.w3.org/2000/svg">
        <path d="M12 2C8.13 2 5 5.13 5 9C5 14.25 12 22 12 22C12 22 19 14.25 19 9C19 5.13 15.87 2 12 2Z" fill="#60a5fa" stroke="#ffffff" stroke-width="1.5"/>
        <circle cx="12" cy="9" r="3" fill="#ffffff"/>
      </svg>
    </div>
  `,
  iconSize: [28, 28],
  iconAnchor: [14, 28],
});

const MapController: React.FC<{
  center: [number, number];
  onPick: (lat: number, lng: number) => void;
  onZoomReady: (zoomIn: () => void, zoomOut: () => void) => void;
}> = ({ center, onPick, onZoomReady }) => {
  const map = useMap();

  useEffect(() => {
    map.setView(center);
  }, [center, map]);

  useEffect(() => {
    onZoomReady(
      () => map.zoomIn(),
      () => map.zoomOut(),
    );
  }, [map, onZoomReady]);

  useMapEvents({
    click(e) {
      onPick(e.latlng.lat, e.latlng.lng);
    },
  });

  return null;
};

/**
 * ChangeLocationModal - Immich-inspired modal for searching places, picking
 * coordinates on a map, or editing latitude/longitude directly.
 */
export const ChangeLocationModal: React.FC<ChangeLocationModalProps> = ({
  photoId,
  initialLat,
  initialLng,
  onClose,
  onSaved,
}) => {
  const hasInitial =
    typeof initialLat === 'number' &&
    typeof initialLng === 'number' &&
    Number.isFinite(initialLat) &&
    Number.isFinite(initialLng);

  const [lat, setLat] = useState<number>(hasInitial ? (initialLat as number) : 20.5937);
  const [lng, setLng] = useState<number>(hasInitial ? (initialLng as number) : 78.9629);
  const [latInput, setLatInput] = useState<string>(String(hasInitial ? initialLat : 20.5937));
  const [lngInput, setLngInput] = useState<string>(String(hasInitial ? initialLng : 78.9629));
  const [searchQuery, setSearchQuery] = useState('');
  const [results, setResults] = useState<PlaceResult[]>([]);
  const [isSearching, setIsSearching] = useState(false);
  const [isSaving, setIsSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [zoomFns, setZoomFns] = useState<{ in: () => void; out: () => void } | null>(null);

  const updateCoords = useCallback((nextLat: number, nextLng: number) => {
    setLat(nextLat);
    setLng(nextLng);
    setLatInput(String(nextLat));
    setLngInput(String(nextLng));
  }, []);

  const handleZoomReady = useCallback((zoomIn: () => void, zoomOut: () => void) => {
    setZoomFns({ in: zoomIn, out: zoomOut });
  }, []);

  const handleSearch = async (e?: React.FormEvent) => {
    e?.preventDefault();
    const q = searchQuery.trim();
    if (!q) {
      setResults([]);
      return;
    }
    setIsSearching(true);
    setError(null);
    try {
      const res = await fetch(
        `https://nominatim.openstreetmap.org/search?format=json&q=${encodeURIComponent(q)}&limit=5`,
      );
      if (res.ok) {
        const data = (await res.json()) as PlaceResult[];
        setResults(data);
      }
    } catch {
      setError('Place search unavailable (check network). You can still pick on the map.');
    } finally {
      setIsSearching(false);
    }
  };

  const handleConfirm = async () => {
    const parsedLat = Number(latInput);
    const parsedLng = Number(lngInput);
    if (!Number.isFinite(parsedLat) || !Number.isFinite(parsedLng)) {
      setError('Please enter valid numeric coordinates.');
      return;
    }
    setIsSaving(true);
    setError(null);
    try {
      const res = await fetch(`${API_BASE}/api/v1/photos/${photoId}/location`, {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ latitude: parsedLat, longitude: parsedLng }),
      });
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      onSaved();
      onClose();
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Failed to save location');
    } finally {
      setIsSaving(false);
    }
  };

  return (
    <div
      className="fixed inset-0 z-[100] flex items-center justify-center bg-black/75 backdrop-blur-sm p-4"
      onClick={onClose}
    >
      <div
        className="w-full max-w-lg rounded-2xl border border-white/10 bg-[#171615] shadow-2xl overflow-hidden text-[#f5f0ed]"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <div className="flex items-center justify-between px-5 py-4 border-b border-white/10">
          <div className="flex items-center gap-2.5">
            <MapPin size={18} className="text-[#a8a29e]" />
            <h2 className="text-sm font-semibold">Change location</h2>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="p-1.5 rounded-lg text-gray-400 hover:text-white hover:bg-white/10 transition-colors cursor-pointer"
          >
            <X size={16} />
          </button>
        </div>

        <div className="p-5 space-y-4">
          {/* Place search */}
          <form onSubmit={handleSearch} className="relative">
            <Search
              size={15}
              className="absolute left-3.5 top-1/2 -translate-y-1/2 text-gray-400 pointer-events-none"
            />
            <input
              type="text"
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
              placeholder="Search places"
              className="w-full pl-10 pr-10 py-2 rounded-full bg-[#211f1e] border border-white/10 text-xs text-white placeholder:text-gray-500 focus:outline-none focus:border-white/25"
            />
            {isSearching && (
              <Loader2
                size={14}
                className="absolute right-3.5 top-1/2 -translate-y-1/2 text-gray-400 animate-spin"
              />
            )}

            {results.length > 0 && (
              <div className="absolute left-0 right-0 top-full mt-1.5 z-[1200] rounded-xl border border-white/10 bg-[#211f1e] shadow-2xl overflow-hidden">
                {results.map((place) => (
                  <button
                    key={place.place_id}
                    type="button"
                    onClick={() => {
                      updateCoords(Number(place.lat), Number(place.lon));
                      setResults([]);
                      setSearchQuery(place.display_name.split(',')[0]);
                    }}
                    className="w-full text-left px-3.5 py-2 text-xs text-gray-200 hover:bg-white/10 border-b border-white/5 last:border-b-0 truncate cursor-pointer"
                  >
                    {place.display_name}
                  </button>
                ))}
              </div>
            )}
          </form>

          {/* Interactive Map */}
          <div className="space-y-1.5">
            <p className="text-xs text-gray-400">Pick a location</p>
            <div className="relative w-full h-72 rounded-xl overflow-hidden border border-white/10 bg-[#100e0d]">
              <MapContainer
                center={[lat, lng]}
                zoom={hasInitial ? 10 : 5}
                zoomControl={false}
                style={{ width: '100%', height: '100%', background: '#141416' }}
              >
                <TileLayer
                  attribution={MAP_STYLES[0].attribution}
                  url={tileUrl(MAP_STYLES[0])}
                  className={MAP_STYLES[0].className}
                />
                <MapController
                  center={[lat, lng]}
                  onPick={updateCoords}
                  onZoomReady={handleZoomReady}
                />
                <Marker
                  position={[lat, lng]}
                  icon={PIN_ICON}
                  draggable
                  eventHandlers={{
                    dragend(e) {
                      const pos = e.target.getLatLng();
                      updateCoords(pos.lat, pos.lng);
                    },
                  }}
                />
              </MapContainer>

              {/* Zoom controls matching Immich */}
              <div className="absolute top-3 left-3 z-[1000] flex flex-col rounded-lg overflow-hidden border border-white/15 bg-white text-black shadow-md">
                <button
                  type="button"
                  onClick={() => zoomFns?.in()}
                  className="p-1.5 hover:bg-gray-200 border-b border-gray-300 cursor-pointer"
                  title="Zoom in"
                >
                  <Plus size={14} />
                </button>
                <button
                  type="button"
                  onClick={() => zoomFns?.out()}
                  className="p-1.5 hover:bg-gray-200 cursor-pointer"
                  title="Zoom out"
                >
                  <Minus size={14} />
                </button>
              </div>
            </div>
          </div>

          {/* Lat / Lng inputs */}
          <div className="grid grid-cols-2 gap-3">
            <label className="space-y-1">
              <span className="text-xs text-gray-400">Latitude</span>
              <input
                type="text"
                value={latInput}
                onChange={(e) => {
                  setLatInput(e.target.value);
                  const n = Number(e.target.value);
                  if (Number.isFinite(n) && n >= -90 && n <= 90) setLat(n);
                }}
                className="w-full px-3 py-2 rounded-lg bg-[#211f1e] border border-white/10 text-xs font-mono text-white focus:outline-none focus:border-white/25"
              />
            </label>
            <label className="space-y-1">
              <span className="text-xs text-gray-400">Longitude</span>
              <input
                type="text"
                value={lngInput}
                onChange={(e) => {
                  setLngInput(e.target.value);
                  const n = Number(e.target.value);
                  if (Number.isFinite(n) && n >= -180 && n <= 180) setLng(n);
                }}
                className="w-full px-3 py-2 rounded-lg bg-[#211f1e] border border-white/10 text-xs font-mono text-white focus:outline-none focus:border-white/25"
              />
            </label>
          </div>

          {error && <p className="text-xs text-rose-400">{error}</p>}

          {/* Footer actions */}
          <div className="grid grid-cols-2 gap-3 pt-1">
            <button
              type="button"
              onClick={onClose}
              className="py-2.5 rounded-full bg-[#e5e2e0] hover:bg-white text-[#151312] text-xs font-semibold transition-colors cursor-pointer"
            >
              Cancel
            </button>
            <button
              type="button"
              onClick={handleConfirm}
              disabled={isSaving}
              className="py-2.5 rounded-full bg-[#93c5fd] hover:bg-[#bfdbfe] text-[#0f172a] text-xs font-semibold transition-colors cursor-pointer disabled:opacity-50"
            >
              {isSaving ? 'Saving...' : 'Confirm'}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
};
