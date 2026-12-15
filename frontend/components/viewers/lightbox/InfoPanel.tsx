import React, { useEffect, useRef, useState } from 'react';
import { MapPin, Edit2, Save, X, Calendar, Camera, Type, FileText, Check, Copy, Loader2, Sparkles, Users, Plus, Pencil } from 'lucide-react';
import { ChangeLocationModal } from './ChangeLocationModal';
import { useNavigate } from 'react-router-dom';
import { Photo } from '@/types';
import { API_BASE, resolveUrl } from '@/constants';
import { formatDuration } from '@/utils/formatDuration';
import { MapContainer, TileLayer, Marker, useMap } from 'react-leaflet';
import L from 'leaflet';
import 'leaflet/dist/leaflet.css';
import { useTelemetry } from '@/hooks/useTelemetry';

interface ChangeMapViewProps {
  center: [number, number];
  zoom: number;
}

/**
 * Imperatively re-centers the Leaflet map when center/zoom props change.
 */
const ChangeMapView: React.FC<ChangeMapViewProps> = ({ center, zoom }) => {
  const map = useMap();
  useEffect(() => {
    map.setView(center, zoom);
  }, [center, zoom, map]);
  return null;
};

const formatFileSize = (bytes?: number | null): string => {
  if (!bytes || bytes <= 0) return "--";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
};

/**
 * Renders a square avatar for a person: if `src` is a full-photo `/thumbnail`
 * fallback and `faceBoxJson` is provided, crops strictly to the face bbox;
 * otherwise `src` is already a padded face crop and is rendered directly.
 */
const FaceCropAvatar: React.FC<{
  src: string;
  alt: string;
  faceBoxJson?: string | null;
  photoWidth?: number | null;
  photoHeight?: number | null;
  className?: string;
}> = ({ src, alt, faceBoxJson, photoWidth, photoHeight, className = 'w-20 h-20 rounded-xl' }) => {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [croppedReady, setCroppedReady] = useState(false);
  const needsCanvasCrop = Boolean(faceBoxJson && src && /\/thumbnail(?:$|\?)/.test(src));

  useEffect(() => {
    setCroppedReady(false);
    if (!needsCanvasCrop || !faceBoxJson || !src) return;
    let parsed: { x: number; y: number; w: number; h: number } | null = null;
    try {
      const raw = JSON.parse(faceBoxJson);
      if (Array.isArray(raw) && raw.length >= 4) {
        parsed = { x: Number(raw[0]), y: Number(raw[1]), w: Number(raw[2]), h: Number(raw[3]) };
      } else if (raw && typeof raw === 'object' && 'x' in raw) {
        parsed = { x: Number(raw.x), y: Number(raw.y), w: Number(raw.w), h: Number(raw.h) };
      }
    } catch {
      return;
    }
    if (!parsed || parsed.w <= 0 || parsed.h <= 0) return;

    let cancelled = false;
    const img = new Image();
    img.crossOrigin = 'anonymous';
    img.onload = () => {
      if (cancelled) return;
      const canvas = canvasRef.current;
      if (!canvas) return;
      const ctx = canvas.getContext('2d');
      if (!ctx || !parsed) return;

      const natW = img.naturalWidth;
      const natH = img.naturalHeight;
      if (natW <= 0 || natH <= 0) return;

      let nx = parsed.x;
      let ny = parsed.y;
      let nw = parsed.w;
      let nh = parsed.h;

      if (nx > 1 || ny > 1 || nw > 1 || nh > 1) {
        const refW = photoWidth && photoWidth > 0 ? photoWidth : natW;
        const refH = photoHeight && photoHeight > 0 ? photoHeight : natH;
        const maxDim = Math.max(refW, refH);
        const workScale = maxDim > 2048 ? 2048 / maxDim : 1;
        const workW = Math.round(refW * workScale);
        const workH = Math.round(refH * workScale);
        const useWork = workScale < 1 && nx + nw <= workW + 2 && ny + nh <= workH + 2;
        const denomW = useWork ? workW : refW;
        const denomH = useWork ? workH : refH;
        nx /= denomW;
        ny /= denomH;
        nw /= denomW;
        nh /= denomH;
      }

      // Square crop centered on the face with ~25% breathing room.
      const cx = (nx + nw / 2) * natW;
      const cy = (ny + nh / 2) * natH;
      const side = Math.max(nw * natW, nh * natH) * 1.35;
      const sx = Math.max(0, Math.min(natW - side, cx - side / 2));
      const sy = Math.max(0, Math.min(natH - side, cy - side / 2));
      const sSize = Math.min(side, natW - sx, natH - sy);

      ctx.clearRect(0, 0, canvas.width, canvas.height);
      ctx.drawImage(img, sx, sy, sSize, sSize, 0, 0, canvas.width, canvas.height);
      setCroppedReady(true);
    };
    img.src = src;
    return () => {
      cancelled = true;
    };
  }, [src, faceBoxJson, photoWidth, photoHeight, needsCanvasCrop]);

  return (
    <div className={`relative overflow-hidden bg-black/30 shrink-0 ${className}`}>
      {needsCanvasCrop && (
        <canvas
          ref={canvasRef}
          width={160}
          height={160}
          aria-label={alt}
          className={`w-full h-full block ${croppedReady ? 'opacity-100' : 'opacity-0'}`}
        />
      )}
      {(!needsCanvasCrop || !croppedReady) && (
        <img
          src={src}
          alt={alt}
          className="absolute inset-0 w-full h-full object-cover"
        />
      )}
    </div>
  );
};

interface InfoPanelProps {
  photo: Photo;
  metadata: Photo | null;
  onMetadataUpdated?: () => void;
  hasFaces?: boolean;
  isFaceTaggingActive?: boolean;
  onToggleFaceTagging?: () => void;
  onRescanFaces?: () => void;
  onHoverPerson?: (personId: number | null) => void;
}

/**
 * Side panel showing technical details, editable metadata, OCR text, people and map.
 * Syncs local form state from photo/metadata and exposes save/OCR actions.
 */
export const InfoPanel: React.FC<InfoPanelProps> = ({
  photo,
  metadata,
  onMetadataUpdated,
  hasFaces = false,
  isFaceTaggingActive = false,
  onToggleFaceTagging,
  onRescanFaces,
  onHoverPerson,
}) => {
  const navigate = useNavigate();
  const { logAction } = useTelemetry();
  const [isEditing, setIsEditing] = useState(false);
  const [isLocationModalOpen, setIsLocationModalOpen] = useState(false);
  const [isSaving, setIsSaving] = useState(false);
  const [isCaptionEditing, setIsCaptionEditing] = useState(false);
  const [captionDraft, setCaptionDraft] = useState('');
  const [ocrText, setOcrText] = useState<string>('');
  const [isExtractingOcr, setIsExtractingOcr] = useState(false);
  const [ocrCopied, setOcrCopied] = useState(false);

  // Form states
  const [dateTaken, setDateTaken] = useState('');
  const [caption, setCaption] = useState('');
  const [city, setCity] = useState('');
  const [stateName, setStateName] = useState('');
  const [country, setCountry] = useState('');
  const [exifMake, setExifMake] = useState('');
  const [exifModel, setExifModel] = useState('');
  const [exifFocalLength, setExifFocalLength] = useState('');
  const [exifIso, setExifIso] = useState('');

  useEffect(() => {
    const p = metadata || photo;
    if (p) {
      setDateTaken(p.date_taken ? new Date(p.date_taken).toISOString().slice(0, 16) : '');
      setCaption(p.caption || '');
      setCaptionDraft(p.caption || '');
      setOcrText(p.ocr_text || '');
      setIsCaptionEditing(false);
      setCity(p.city || '');
      setStateName(p.state || '');
      setCountry(p.country || '');
      setExifMake(p.exif_make || '');
      setExifModel(p.exif_model || '');
      setExifFocalLength(p.exif_focal_length ? String(p.exif_focal_length) : '');
      setExifIso(p.exif_iso ? String(p.exif_iso) : '');
    }
  }, [metadata, photo]);

  /** Triggers backend OCR extraction for the current photo and stores the result. */
  const handleExtractOcr = async () => {
    logAction('InfoPanel', 'extract_ocr', { photoId: photo.id });
    setIsExtractingOcr(true);
    try {
      const res = await fetch(`${API_BASE}/api/v1/photos/${photo.id}/ocr-bboxes`, {
        method: 'POST',
      });
      if (res.ok) {
        const data = await res.json();
        if (data.ocr_text) {
          setOcrText(data.ocr_text);
          onMetadataUpdated?.();
        }
      }
    } catch (e) {
      console.error('Failed to extract OCR:', e);
    } finally {
      setIsExtractingOcr(false);
    }
  };

  /** Copies extracted OCR text to the clipboard with temporary copied feedback. */
  const handleCopyOcr = () => {
    if (!ocrText) return;
    navigator.clipboard.writeText(ocrText);
    setOcrCopied(true);
    setTimeout(() => setOcrCopied(false), 2000);
  };

  /** Saves the caption draft to the backend and exits caption edit mode on success. */
  const handleSaveCaption = async () => {
    logAction('InfoPanel', 'save_caption', { photoId: photo.id });
    setIsSaving(true);
    try {
      const res = await fetch(`${API_BASE}/api/v1/photos/${photo.id}/metadata`, {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ caption: captionDraft.trim() }),
      });

      if (res.ok) {
        setCaption(captionDraft.trim());
        setIsCaptionEditing(false);
        onMetadataUpdated?.();
      }
    } catch (e) {
      console.error('Failed to save caption:', e);
    } finally {
      setIsSaving(false);
    }
  };

  /** Saves all editable metadata fields (date, location, EXIF) to the backend. */
  const handleSaveMetadata = async () => {
    logAction('InfoPanel', 'save_metadata', { photoId: photo.id });
    setIsSaving(true);
    try {
      const res = await fetch(`${API_BASE}/api/v1/photos/${photo.id}/metadata`, {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          date_taken: dateTaken ? new Date(dateTaken).toISOString() : null,
          caption: caption.trim(),
          city: city.trim() || null,
          state: stateName.trim() || null,
          country: country.trim() || null,
          exif_make: exifMake.trim() || null,
          exif_model: exifModel.trim() || null,
          exif_focal_length: exifFocalLength ? parseFloat(exifFocalLength) : null,
          exif_iso: exifIso ? parseInt(exifIso, 10) : null,
        }),
      });

      if (res.ok) {
        setIsEditing(false);
        onMetadataUpdated?.();
      }
    } catch (e) {
      console.error('Failed to save metadata:', e);
    } finally {
      setIsSaving(false);
    }
  };

  const displayDateRaw = metadata?.date_taken || photo.date_taken || photo.date;
  const displayDate = (() => {
    if (!displayDateRaw) return '--';
    const d = new Date(displayDateRaw);
    if (Number.isNaN(d.getTime())) return '--';
    const date = d.toLocaleDateString('en-US', { month: 'short', day: 'numeric', year: 'numeric' });
    const time = d.toLocaleTimeString('en-US', { hour: '2-digit', minute: '2-digit' });
    return `${date} · ${time}`;
  })();

  return (
    <div className="w-80 h-full bg-surface/50 border-r border-white/5 animate-in slide-in-from-left duration-500 overflow-y-auto custom-scrollbar z-30">
      <div className="p-6 space-y-8">
        {/* Header Action: Toggle Metadata Edit Mode */}
        <div className="flex items-center justify-between pb-2 border-b border-white/10">
          <h3 className="text-xs font-bold uppercase tracking-[0.2em] text-gray-400">Info</h3>
          {!isEditing ? (
            <button
              onClick={() => setIsEditing(true)}
              className="px-2.5 py-1 rounded-lg bg-white/10 hover:bg-white/20 text-xs font-medium text-white transition-colors flex items-center gap-1.5"
            >
              <Edit2 size={12} />
              <span>Edit Metadata</span>
            </button>
          ) : (
            <div className="flex items-center gap-1.5">
              <button
                onClick={() => setIsEditing(false)}
                className="p-1 rounded-lg bg-white/10 hover:bg-white/20 text-gray-300"
              >
                <X size={14} />
              </button>
              <button
                onClick={handleSaveMetadata}
                disabled={isSaving}
                className="px-2.5 py-1 rounded-lg bg-primary text-black font-semibold text-xs hover:bg-primary/90 transition-colors flex items-center gap-1"
              >
                <Save size={12} />
                <span>{isSaving ? 'Saving...' : 'Save'}</span>
              </button>
            </div>
          )}
        </div>

        {/* Inline EXIF / Metadata Form when Edit Mode is active */}
        {isEditing && (
          <div className="p-4 rounded-xl bg-white/5 border border-white/15 space-y-4">
            <div>
              <label className="text-[10px] font-bold text-gray-400 uppercase tracking-widest flex items-center gap-1.5 mb-1">
                <Calendar size={12} /> Date & Time
              </label>
              <input
                type="datetime-local"
                value={dateTaken}
                onChange={(e) => setDateTaken(e.target.value)}
                className="w-full px-2.5 py-1.5 rounded-lg bg-black/40 border border-white/20 text-xs text-white focus:outline-none focus:border-primary"
              />
            </div>

            <div>
              <label className="text-[10px] font-bold text-gray-400 uppercase tracking-widest flex items-center gap-1.5 mb-1">
                <Type size={12} /> Caption
              </label>
              <input
                type="text"
                value={caption}
                onChange={(e) => setCaption(e.target.value)}
                placeholder="Add photo caption..."
                className="w-full px-2.5 py-1.5 rounded-lg bg-black/40 border border-white/20 text-xs text-white focus:outline-none focus:border-primary"
              />
            </div>

            <div>
              <label className="text-[10px] font-bold text-gray-400 uppercase tracking-widest flex items-center gap-1.5 mb-1">
                <MapPin size={12} /> Location (City, State, Country)
              </label>
              <div className="grid grid-cols-3 gap-1.5">
                <input
                  type="text"
                  placeholder="City"
                  value={city}
                  onChange={(e) => setCity(e.target.value)}
                  className="px-2 py-1.5 rounded-lg bg-black/40 border border-white/20 text-xs text-white"
                />
                <input
                  type="text"
                  placeholder="State"
                  value={stateName}
                  onChange={(e) => setStateName(e.target.value)}
                  className="px-2 py-1.5 rounded-lg bg-black/40 border border-white/20 text-xs text-white"
                />
                <input
                  type="text"
                  placeholder="Country"
                  value={country}
                  onChange={(e) => setCountry(e.target.value)}
                  className="px-2 py-1.5 rounded-lg bg-black/40 border border-white/20 text-xs text-white"
                />
              </div>
            </div>

            <div>
              <label className="text-[10px] font-bold text-gray-400 uppercase tracking-widest flex items-center gap-1.5 mb-1">
                <Camera size={12} /> Camera EXIF Info
              </label>
              <div className="grid grid-cols-2 gap-1.5 mb-1.5">
                <input
                  type="text"
                  placeholder="Make (e.g. Sony)"
                  value={exifMake}
                  onChange={(e) => setExifMake(e.target.value)}
                  className="px-2 py-1.5 rounded-lg bg-black/40 border border-white/20 text-xs text-white"
                />
                <input
                  type="text"
                  placeholder="Model (e.g. A7IV)"
                  value={exifModel}
                  onChange={(e) => setExifModel(e.target.value)}
                  className="px-2 py-1.5 rounded-lg bg-black/40 border border-white/20 text-xs text-white"
                />
              </div>
              <div className="grid grid-cols-2 gap-1.5">
                <input
                  type="number"
                  placeholder="Focal (mm)"
                  value={exifFocalLength}
                  onChange={(e) => setExifFocalLength(e.target.value)}
                  className="px-2 py-1.5 rounded-lg bg-black/40 border border-white/20 text-xs text-white"
                />
                <input
                  type="number"
                  placeholder="ISO"
                  value={exifIso}
                  onChange={(e) => setExifIso(e.target.value)}
                  className="px-2 py-1.5 rounded-lg bg-black/40 border border-white/20 text-xs text-white"
                />
              </div>
            </div>
          </div>
        )}

        <section className="space-y-4">
          <h3 className="text-[10px] font-bold uppercase tracking-[0.3em] text-gray-500">Technical Details</h3>
          <div className="grid grid-cols-2 gap-y-6 gap-x-4">
            <div className="space-y-1 col-span-2">
              <p className="text-[10px] font-bold text-gray-600 uppercase tracking-widest">Date &amp; Time</p>
              <p className="text-xs text-white font-mono">{displayDate}</p>
            </div>
            <div className="space-y-1">
              <p className="text-[10px] font-bold text-gray-600 uppercase tracking-widest">Dimensions</p>
              <p className="text-xs text-white font-mono">{photo.width} × {photo.height}</p>
            </div>
            {photo.type === 'video' && (
              <>
                {photo.duration != null && (
                  <div className="space-y-1">
                    <p className="text-[10px] font-bold text-gray-600 uppercase tracking-widest">Duration</p>
                    <p className="text-xs text-white font-mono">{formatDuration(photo.duration)}</p>
                  </div>
                )}
                {photo.codec && (
                  <div className="space-y-1">
                    <p className="text-[10px] font-bold text-gray-600 uppercase tracking-widest">Codec</p>
                    <p className="text-xs text-white font-mono uppercase">{photo.codec}</p>
                  </div>
                )}
                {photo.fps != null && (
                  <div className="space-y-1">
                    <p className="text-[10px] font-bold text-gray-600 uppercase tracking-widest">FPS</p>
                    <p className="text-xs text-white font-mono">{photo.fps.toFixed(1)}</p>
                  </div>
                )}
                {photo.audio_codec && (
                  <div className="space-y-1">
                    <p className="text-[10px] font-bold text-gray-600 uppercase tracking-widest">Audio</p>
                    <p className="text-xs text-white font-mono uppercase">{photo.audio_codec}</p>
                  </div>
                )}
              </>
            )}
            <div className="space-y-1">
              <p className="text-[10px] font-bold text-gray-600 uppercase tracking-widest">Size</p>
              <p className="text-xs text-white font-mono">{formatFileSize(metadata?.file_size ?? photo.file_size)}</p>
            </div>
          </div>
        </section>

        {metadata?.summary && (
          <section className="space-y-2 pt-6 border-t border-white/5">
            <h3 className="text-[10px] font-bold text-gray-600 uppercase tracking-widest">AI Summary</h3>
            <p className="text-xs text-gray-400 leading-relaxed bg-white/5 p-3 rounded-lg border border-white/5">{metadata.summary}</p>
          </section>
        )}

        {/* ── Extracted Text (OCR) ── */}
        <section className="space-y-2.5 pt-6 border-t border-white/5">
          <div className="flex items-center justify-between">
            <h3 className="text-[10px] font-bold text-gray-400 uppercase tracking-widest flex items-center gap-1.5">
              <FileText size={12} className="text-blue-400" />
              Extracted Text (OCR)
            </h3>
            {ocrText && (
              <button
                onClick={handleCopyOcr}
                className="flex items-center gap-1 text-[11px] px-2 py-0.5 rounded bg-white/5 hover:bg-white/10 text-gray-300 hover:text-white transition-colors"
                title="Copy text to clipboard"
              >
                {ocrCopied ? (
                  <>
                    <Check size={11} className="text-green-400" />
                    <span className="text-green-400">Copied</span>
                  </>
                ) : (
                  <>
                    <Copy size={11} />
                    <span>Copy</span>
                  </>
                )}
              </button>
            )}
          </div>

          {ocrText ? (
            <div className="p-3 rounded-xl bg-white/[0.03] border border-white/10 text-xs text-gray-300 font-mono leading-relaxed whitespace-pre-wrap break-words max-h-48 overflow-y-auto custom-scrollbar">
              {ocrText}
            </div>
          ) : (
            <button
              onClick={handleExtractOcr}
              disabled={isExtractingOcr}
              className="w-full py-2.5 px-3 rounded-xl bg-blue-500/10 hover:bg-blue-500/20 border border-blue-500/20 text-blue-400 hover:text-blue-300 text-xs font-medium flex items-center justify-center gap-2 transition-all active:scale-[0.98] disabled:opacity-50"
            >
              {isExtractingOcr ? (
                <>
                  <Loader2 size={13} className="animate-spin text-blue-400" />
                  <span>Scanning text in photo...</span>
                </>
              ) : (
                <>
                  <Sparkles size={13} />
                  <span>Extract Text (OCR)</span>
                </>
              )}
            </button>
          )}
        </section>

        {(() => {
          const peopleList =
            (metadata?.people && metadata.people.length > 0
              ? metadata.people
              : photo.people) || [];
          const isVideo =
            photo.file_type === 'video' ||
            photo.mime_type?.startsWith('video/') ||
            /\.(mp4|mov|m4v|avi|mkv|webm)$/i.test(photo.filename || '');

          return (
            <section className="space-y-3 pt-6 border-t border-white/5">
              <div className="flex items-center justify-between gap-2">
                <h3 className="text-[10px] font-bold text-gray-500 uppercase tracking-[0.2em] flex items-center gap-1.5 whitespace-nowrap">
                  <Users size={12} className="shrink-0" />
                  <span>People</span>
                </h3>
                {!isVideo && (
                  <div className="flex items-center gap-1">
                    {onRescanFaces && (
                      <button
                        type="button"
                        onClick={onRescanFaces}
                        title={hasFaces ? 'Rescan faces' : 'Scan people'}
                        className="p-1.5 rounded-lg text-gray-400 hover:text-white hover:bg-white/10 transition-colors cursor-pointer"
                      >
                        <Plus size={14} />
                      </button>
                    )}
                    {onToggleFaceTagging && (
                      <button
                        type="button"
                        onClick={onToggleFaceTagging}
                        title={isFaceTaggingActive ? 'Done tagging' : 'Tag / edit people'}
                        className={`p-1.5 rounded-lg transition-colors cursor-pointer ${
                          isFaceTaggingActive
                            ? 'text-primary bg-primary/15'
                            : 'text-gray-400 hover:text-white hover:bg-white/10'
                        }`}
                      >
                        <Pencil size={13} />
                      </button>
                    )}
                  </div>
                )}
              </div>

              {peopleList.length > 0 ? (
                <div className="flex flex-wrap gap-3">
                  {peopleList.map((person: any) => {
                    const isUnnamed =
                      !person.name ||
                      person.name.startsWith('Person #') ||
                      person.name.startsWith('Cluster #');
                    return (
                      <button
                        key={person.uuid || person.id}
                        type="button"
                        onMouseEnter={() =>
                          onHoverPerson?.(typeof person.id === 'number' ? person.id : null)
                        }
                        onMouseLeave={() => onHoverPerson?.(null)}
                        onClick={() => navigate(`/people?personId=${person.uuid || person.id}`)}
                        className="flex flex-col items-start w-20 group cursor-pointer text-left"
                      >
                        {person.cover_face_thumbnail ? (
                          <FaceCropAvatar
                            src={resolveUrl(person.cover_face_thumbnail)}
                            alt={person.name}
                            faceBoxJson={person.face_box_json}
                            photoWidth={metadata?.width || photo.width}
                            photoHeight={metadata?.height || photo.height}
                            className="w-20 h-20 rounded-xl border border-white/10 group-hover:border-primary/50 transition-colors"
                          />
                        ) : (
                          <div className="w-20 h-20 rounded-xl bg-white/10 border border-white/10 flex items-center justify-center text-lg font-bold text-gray-300">
                            {(person.name || '?').slice(0, 1).toUpperCase()}
                          </div>
                        )}
                        <span
                          className={`mt-1.5 w-full text-xs font-medium truncate transition-colors ${
                            isUnnamed
                              ? 'text-gray-500 italic group-hover:text-gray-300'
                              : 'text-gray-200 group-hover:text-white'
                          }`}
                        >
                          {person.name}
                        </span>
                      </button>
                    );
                  })}
                </div>
              ) : (
                <p className="text-xs text-gray-500 italic">
                  {hasFaces
                    ? 'Faces detected — click the pencil icon to tag them.'
                    : 'No recognized people in this media.'}
                </p>
              )}
            </section>
          );
        })()}

        <section className="space-y-3 pt-6 border-t border-white/5">
          <div className="flex items-center justify-between">
            <h3 className="text-[10px] font-bold uppercase tracking-[0.3em] text-gray-500 flex items-center gap-2">
              <MapPin size={12} />
              Location
            </h3>
            <button
              type="button"
              onClick={() => setIsLocationModalOpen(true)}
              title="Change location"
              className="p-1.5 rounded-lg text-gray-400 hover:text-white hover:bg-white/10 transition-colors cursor-pointer"
            >
              <Pencil size={13} />
            </button>
          </div>

          {!(photo.location || metadata?.location || photo.latitude || metadata?.latitude || photo.longitude || metadata?.longitude) && (
            <button
              type="button"
              onClick={() => setIsLocationModalOpen(true)}
              className="w-full py-2.5 px-3 rounded-xl border border-dashed border-white/10 hover:border-white/25 text-xs text-gray-400 hover:text-white transition-colors text-left cursor-pointer"
            >
              Add a location...
            </button>
          )}

          {(photo.location || metadata?.location || photo.latitude || metadata?.latitude || photo.longitude || metadata?.longitude) && (
            <div className="space-y-3">

            {(() => {
              const lat = metadata?.latitude || photo.latitude;
              const lng = metadata?.longitude || photo.longitude;
              if (!lat || !lng) return null;
              const center: [number, number] = [Number(lat), Number(lng)];
              return (
                <button
                  onClick={() => navigate('/map')}
                  className="w-full aspect-video rounded-xl overflow-hidden border border-white/10 hover:border-primary/30 transition-all group relative block"
                >
                  <div className="w-full h-full pointer-events-none opacity-80 group-hover:opacity-100 transition-opacity">
                    <MapContainer
                      center={center}
                      zoom={13}
                      style={{ width: '100%', height: '100%', background: '#f4f3f0' }}
                      dragging={false}
                      zoomControl={false}
                      scrollWheelZoom={false}
                      doubleClickZoom={false}
                      boxZoom={false}
                      keyboard={false}
                      touchZoom={false}
                      preferCanvas={true}
                    >
                      <ChangeMapView center={center} zoom={13} />
                      <TileLayer
                        attribution='&copy; OpenStreetMap'
                        url="https://{s}.tile.openstreetmap.org/{z}/{x}/{y}.png"
                      />
                      <Marker
                        position={center}
                        icon={L.divIcon({
                          className: 'custom-mini-marker',
                          html: `
                            <div class="relative flex items-center justify-center transform -translate-y-1/2">
                              <svg class="w-7 h-7 filter drop-shadow-md" viewBox="0 0 24 24" fill="none" xmlns="http://www.w3.org/2000/svg">
                                <path d="M12 2C8.13 2 5 5.13 5 9C5 14.25 12 22 12 22C12 22 19 14.25 19 9C19 5.13 15.87 2 12 2Z" fill="#2563eb" stroke="#ffffff" stroke-width="1.5"/>
                                <circle cx="12" cy="9" r="3" fill="#ffffff"/>
                              </svg>
                            </div>
                          `,
                          iconSize: [28, 28],
                          iconAnchor: [14, 28]
                        })}
                      />
                    </MapContainer>
                  </div>
                  <div className="absolute inset-0 bg-black/20 group-hover:bg-transparent transition-colors z-[1000] pointer-events-none" />
                  <div className="absolute bottom-2 right-2 bg-black/70 text-[10px] text-white px-2 py-1 rounded-full opacity-0 group-hover:opacity-100 transition-opacity z-[1000] pointer-events-none">
                    Open Map →
                  </div>
                </button>
              );
            })()}

            <div className="flex flex-col gap-1">
              <p className="text-white font-bold text-lg leading-tight">{photo.location || metadata?.location}</p>
              {metadata?.city && (
                <p className="text-gray-400 text-xs font-mono">{metadata.city}, {metadata.state}</p>
              )}
              {(metadata?.latitude || metadata?.longitude) && (
                <p className="text-primary/60 text-[10px] font-mono mt-2 tracking-wider">
                  {metadata.latitude?.toFixed(6)}, {metadata.longitude?.toFixed(6)}
                </p>
              )}
            </div>
            </div>
          )}
        </section>

        {!isEditing && (
          <section className="space-y-3 pt-6 border-t border-white/5">
            <div className="flex items-center justify-between">
              <h3 className="text-[10px] font-bold uppercase tracking-[0.3em] text-gray-500 flex items-center gap-2">
                <Type size={12} />
                Caption
              </h3>
              {!isCaptionEditing && (
                <button
                  onClick={() => { setCaptionDraft(caption); setIsCaptionEditing(true); }}
                  className="p-1.5 rounded-lg bg-white/10 hover:bg-white/20 text-gray-300 hover:text-white transition-colors"
                  aria-label={caption ? 'Edit caption' : 'Add caption'}
                  title={caption ? 'Edit caption' : 'Add caption'}
                >
                  <Edit2 size={12} />
                </button>
              )}
            </div>

            {isCaptionEditing ? (
              <div className="space-y-2">
                <textarea
                  value={captionDraft}
                  onChange={(e) => setCaptionDraft(e.target.value)}
                  placeholder="Write a caption for this photo..."
                  rows={3}
                  autoFocus
                  aria-label="Caption"
                  className="w-full px-2.5 py-2 rounded-lg bg-black/40 border border-white/20 text-xs text-white resize-none focus:outline-none focus:border-primary placeholder:text-gray-500"
                />
                <div className="flex items-center justify-end gap-1.5">
                  <button
                    onClick={() => setIsCaptionEditing(false)}
                    className="px-2.5 py-1 rounded-lg bg-white/10 hover:bg-white/20 text-gray-300 text-xs font-medium transition-colors"
                  >
                    Cancel
                  </button>
                  <button
                    onClick={handleSaveCaption}
                    disabled={isSaving}
                    className="px-2.5 py-1 rounded-lg bg-primary text-black font-semibold text-xs hover:bg-primary/90 disabled:opacity-50 transition-colors flex items-center gap-1"
                  >
                    <Save size={12} />
                    <span>{isSaving ? 'Saving...' : 'Save'}</span>
                  </button>
                </div>
              </div>
            ) : caption ? (
              <p className="text-sm text-white/90 leading-relaxed whitespace-pre-wrap break-words">{caption}</p>
            ) : (
              <button
                onClick={() => { setCaptionDraft(''); setIsCaptionEditing(true); }}
                className="w-full text-left px-3 py-2.5 rounded-lg border border-dashed border-white/15 text-xs text-gray-400 hover:text-white hover:border-white/30 hover:bg-white/5 transition-colors"
              >
                Add a caption…
              </button>
            )}
          </section>
        )}
      </div>

      {isLocationModalOpen && (
        <ChangeLocationModal
          photoId={photo.id}
          initialLat={metadata?.latitude ?? photo.latitude}
          initialLng={metadata?.longitude ?? photo.longitude}
          onClose={() => setIsLocationModalOpen(false)}
          onSaved={() => {
            onMetadataUpdated?.();
          }}
        />
      )}
    </div>
  );
};
