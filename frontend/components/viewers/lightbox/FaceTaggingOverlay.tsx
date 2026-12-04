import React, { useEffect, useState, useRef } from 'react';
import { UserCheck, X, Check } from 'lucide-react';
import { API_BASE } from '@/constants';
import { Photo } from '@/types';
import { useTelemetry } from '../../../hooks/useTelemetry';
import { useImageBounds } from './useImageBounds';

interface FaceData {
  photo_id: number;
  person_id: number | null;
  person_name: string;
  face_box: string | null; // e.g. '{"x":0.2,"y":0.2,"w":0.3,"h":0.3}' or [x,y,w,h]
  confidence?: number;
}

interface FaceTaggingOverlayProps {
  photo: Photo;
  onClose: () => void;
  onTagUpdated?: () => void;
  zoomScale?: number;
  offset?: { x: number; y: number };
  containerRef?: React.RefObject<HTMLDivElement | null>;
  /** When false, face boxes are invisible until hovered (or highlighted from InfoPanel). */
  isTaggingMode?: boolean;
  highlightedPersonId?: number | null;
  refreshKey?: number;
}

/**
 * Overlay that fetches detected faces for the photo and lets the user
 * assign person names via bounding-box popovers aligned to the image bounds.
 */
export const FaceTaggingOverlay: React.FC<FaceTaggingOverlayProps> = ({
  photo,
  onClose,
  onTagUpdated,
  zoomScale = 1,
  offset = { x: 0, y: 0 },
  containerRef,
  isTaggingMode = true,
  highlightedPersonId = null,
  refreshKey = 0,
}) => {
  const { logAction } = useTelemetry();
  const [faces, setFaces] = useState<FaceData[]>([]);
  const [activeFaceIndex, setActiveFaceIndex] = useState<number | null>(null);
  const [nameInput, setNameInput] = useState('');
  const [isSaving, setIsSaving] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);

  const imageBounds = useImageBounds(photo, containerRef, rootRef, zoomScale, offset);

  useEffect(() => {
    let isCurrent = true;
    const fetchFaces = async () => {
      try {
        const res = await fetch(`${API_BASE}/api/v1/photos/${photo.id}/faces`);
        if (res.ok && isCurrent) {
          const data = await res.json();
          setFaces(data.faces || []);
        }
      } catch (e) {
        console.error('Failed to fetch photo faces:', e);
      }
    };
    void fetchFaces();
    return () => { isCurrent = false; };
  }, [photo.id, refreshKey]);

  /**
   * Parses a stored face_box (JSON string or array) into normalized {x,y,w,h}.
   * @param rawBox - Raw box value from the API; null yields a centered fallback.
   * @returns Normalized bounding box with 0-1 coordinates.
   */
  const parseBox = (rawBox: string | null) => {
    const normalize = (b: { x: number; y: number; w: number; h: number }) => {
      if (b.x > 1 || b.y > 1 || b.w > 1 || b.h > 1) {
        const imgW = photo.width || 0;
        const imgH = photo.height || 0;
        if (imgW > 0 && imgH > 0) {
          // Worker face analysis runs on a 2048px max-dim working copy for >2048px photos.
          const maxDim = Math.max(imgW, imgH);
          const workScale = maxDim > 2048 ? 2048 / maxDim : 1;
          const workW = Math.round(imgW * workScale);
          const workH = Math.round(imgH * workScale);
          const useWorkingDims =
            workScale < 1 && b.x + b.w <= workW + 2 && b.y + b.h <= workH + 2;
          const denomW = useWorkingDims ? workW : imgW;
          const denomH = useWorkingDims ? workH : imgH;
          return {
            x: b.x / denomW,
            y: b.y / denomH,
            w: b.w / denomW,
            h: b.h / denomH,
          };
        }
      }
      return b;
    };

    if (!rawBox) return { x: 0.3, y: 0.2, w: 0.4, h: 0.4 };
    try {
      if (typeof rawBox === 'string') {
        const parsed = JSON.parse(rawBox);
        if (Array.isArray(parsed)) {
          return normalize({ x: parsed[0], y: parsed[1], w: parsed[2], h: parsed[3] });
        }
        return normalize(parsed);
      }
    } catch {
      // fallback box
    }
    return { x: 0.3, y: 0.2, w: 0.4, h: 0.4 };
  };

  /**
   * Persists the entered name for a face box to the backend.
   * @param face - Target face entry whose box/person_id is sent with the new name.
   */
  const handleSaveTag = async (face: FaceData) => {
    if (!nameInput.trim()) return;
    logAction('FaceTaggingOverlay', 'tag_face', { photoId: photo.id, personName: nameInput.trim() });
    setIsSaving(true);
    try {
      const res = await fetch(`${API_BASE}/api/v1/photos/${photo.id}/tag-face`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          person_name: nameInput.trim(),
          face_box: face.face_box,
          person_id: face.person_id,
        }),
      });
      if (res.ok) {
        const data = await res.json();
        setFaces(prev => prev.map(f => f === face ? { ...f, person_name: data.person_name, person_id: data.person_id } : f));
        setActiveFaceIndex(null);
        setNameInput('');
        onTagUpdated?.();
      }
    } catch (e) {
      console.error('Failed to tag face:', e);
    } finally {
      setIsSaving(false);
    }
  };

  return (
    <div className="absolute inset-0 z-30 pointer-events-none flex items-center justify-center" ref={rootRef}>
      {/* Top Banner indicating Face Tagging mode */}
      {isTaggingMode && (
        <div className="absolute top-4 left-1/2 -translate-x-1/2 z-40 px-4 py-2 rounded-full bg-black/85 backdrop-blur-md border border-white/20 text-xs text-white font-medium flex items-center gap-2 shadow-xl pointer-events-auto">
          <UserCheck size={14} className="text-primary" />
          <span>Face Tagging Mode — Click any face box to assign a name</span>
          <button
            onClick={onClose}
            className="ml-2 p-1 rounded-full hover:bg-white/20 text-gray-400 hover:text-white transition-colors cursor-pointer"
          >
            <X size={14} />
          </button>
        </div>
      )}

      {/* Render Face Bounding Boxes inside Image Frame */}
      {faces.length === 0 ? (
        isTaggingMode ? (
          <div className="p-4 rounded-xl bg-black/75 backdrop-blur-md border border-white/10 text-center text-xs text-gray-300 pointer-events-auto">
            No detected face boxes found for this photo.
          </div>
        ) : null
      ) : (
        <div
          className="absolute pointer-events-none"
          style={{
            left: `${imageBounds.left}px`,
            top: `${imageBounds.top}px`,
            width: `${imageBounds.width}px`,
            height: `${imageBounds.height}px`,
          }}
        >
          {faces.map((face, idx) => {
            const box = parseBox(face.face_box);
            const leftPct = `${box.x * 100}%`;
            const topPct = `${box.y * 100}%`;
            const widthPct = `${box.w * 100}%`;
            const heightPct = `${box.h * 100}%`;
            const isSelected = activeFaceIndex === idx;
            const isHighlighted =
              highlightedPersonId !== null && face.person_id === highlightedPersonId;
            const alwaysVisible = isTaggingMode || isSelected || isHighlighted;

            return (
              <div
                key={idx}
                style={{ left: leftPct, top: topPct, width: widthPct, height: heightPct }}
                className={`pointer-events-auto absolute border-2 rounded-lg transition-all duration-150 group ${
                  isTaggingMode ? 'cursor-pointer' : 'cursor-default'
                } ${
                  alwaysVisible
                    ? 'opacity-100 border-primary/90 shadow-lg hover:border-white'
                    : 'opacity-0 border-transparent hover:opacity-100 hover:border-primary/90 hover:shadow-lg'
                }`}
                onClick={(e) => {
                  if (!isTaggingMode) return;
                  e.stopPropagation();
                  setActiveFaceIndex(idx);
                  setNameInput(face.person_name === 'Unknown' ? '' : face.person_name);
                }}
              >
                {/* Face Name Label */}
                <div className="absolute -top-7 left-0 px-2 py-0.5 rounded bg-primary text-black font-semibold text-[11px] whitespace-nowrap shadow-md flex items-center gap-1">
                  <UserCheck size={11} />
                  <span>{face.person_name || 'Tag Person'}</span>
                </div>

                {/* Edit Tag Popover */}
                {isSelected && (
                  <div
                    className="absolute top-full left-0 mt-2 z-50 p-3 rounded-xl bg-surface border border-white/20 shadow-2xl min-w-[200px]"
                    onClick={(e) => e.stopPropagation()}
                  >
                    <p className="text-[11px] text-gray-400 mb-2 font-medium">Tag Person Name</p>
                    <div className="flex gap-2">
                      <input
                        type="text"
                        value={nameInput}
                        onChange={(e) => setNameInput(e.target.value)}
                        placeholder="Enter name..."
                        className="flex-1 px-2.5 py-1.5 rounded-lg bg-white/10 border border-white/20 text-xs text-white focus:outline-none focus:border-primary"
                        autoFocus
                        onKeyDown={(e) => {
                          if (e.key === 'Enter') void handleSaveTag(face);
                          if (e.key === 'Escape') setActiveFaceIndex(null);
                        }}
                      />
                      <button
                        onClick={() => handleSaveTag(face)}
                        disabled={isSaving}
                        className="p-1.5 rounded-lg bg-primary text-black hover:bg-primary/90 transition-colors cursor-pointer"
                      >
                        <Check size={14} />
                      </button>
                    </div>
                  </div>
                )}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
};
