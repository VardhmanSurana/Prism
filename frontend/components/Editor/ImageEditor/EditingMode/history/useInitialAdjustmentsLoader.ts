/**
 * useInitialAdjustmentsLoader.ts
 * Manages photo opening, remote adjustment metadata fetching, and high-res image upgrades.
 */

import { useEffect, useRef } from 'react';
import { API_BASE } from '@/constants';
import { Adjustments, DEFAULT_ADJUSTMENTS } from '../../filterEngine';
import { HistoryEntry, createHistoryEntry, deserializeHistory } from '../../history';
import type { Annotation } from '@plugins/retouch-metadata/AnnotationsPanel/types';

interface UseInitialAdjustmentsLoaderProps {
  src: string;
  photoId?: number | string;
  stateRef: React.MutableRefObject<{
    currentImageSrc: string;
    adjustments: Adjustments;
    history: HistoryEntry[];
  }>;
  setHistory: React.Dispatch<React.SetStateAction<HistoryEntry[]>>;
  setCurrentHistoryIndex: React.Dispatch<React.SetStateAction<number>>;
  setCurrentImageSrc: React.Dispatch<React.SetStateAction<string>>;
  setAdjustments: React.Dispatch<React.SetStateAction<Adjustments>>;
  setCustomVariables: React.Dispatch<React.SetStateAction<Record<string, any>>>;
  setTotalRotation: React.Dispatch<React.SetStateAction<number>>;
  setStraightenAngle: React.Dispatch<React.SetStateAction<number>>;
  setFlipH: React.Dispatch<React.SetStateAction<boolean>>;
  setFlipV: React.Dispatch<React.SetStateAction<boolean>>;
  setAnnotations: (annotations: Annotation[]) => void;
  setAnnotationsHistoryPast: React.Dispatch<React.SetStateAction<Annotation[][]>>;
  setAnnotationsHistoryFuture: React.Dispatch<React.SetStateAction<Annotation[][]>>;
  isRestoringHistory: React.MutableRefObject<boolean>;
  /** Set when a stored timeline was restored, so the save effect skips it. */
  skipNextHistorySave: React.MutableRefObject<boolean>;
  previousAdjustmentsRef: React.MutableRefObject<Adjustments>;
  previousRotationRef: React.MutableRefObject<number>;
  previousStraightenRef: React.MutableRefObject<number>;
  previousFlipHRef: React.MutableRefObject<boolean>;
  previousFlipVRef: React.MutableRefObject<boolean>;
}

export function useInitialAdjustmentsLoader({
  src,
  photoId,
  stateRef,
  setHistory,
  setCurrentHistoryIndex,
  setCurrentImageSrc,
  setAdjustments,
  setCustomVariables,
  setTotalRotation,
  setStraightenAngle,
  setFlipH,
  setFlipV,
  setAnnotations,
  setAnnotationsHistoryPast,
  setAnnotationsHistoryFuture,
  isRestoringHistory,
  skipNextHistorySave,
  previousAdjustmentsRef,
  previousRotationRef,
  previousStraightenRef,
  previousFlipHRef,
  previousFlipVRef,
}: UseInitialAdjustmentsLoaderProps) {
  const lastPhotoIdRef = useRef<string | null>(null);
  const initRunIdRef = useRef(0);
  const initialAdjustmentsRef = useRef<Adjustments>(DEFAULT_ADJUSTMENTS);
  const latestSrcRef = useRef(src);
  latestSrcRef.current = src;

  useEffect(() => {
    // Determine the stable canonical photo identifier (preferring explicit photoId prop)
    const canonicalPhotoId = photoId !== undefined && photoId !== null && String(photoId).length > 0
      ? String(photoId)
      : (src.match(/nocache=([^&-]+)/)?.[1] || src.split('?')[0]);

    if (lastPhotoIdRef.current !== canonicalPhotoId) {
      console.log(`[useEditingHistory] Opening photo: "${canonicalPhotoId}" (previous was "${lastPhotoIdRef.current}")`);
      for (const entry of stateRef.current.history) {
        if (entry.imageSrc.startsWith('blob:')) URL.revokeObjectURL(entry.imageSrc);
      }
      const runId = ++initRunIdRef.current;
      lastPhotoIdRef.current = canonicalPhotoId;

      const fetchInitialAdjustments = async () => {
        let initialAdjustments = DEFAULT_ADJUSTMENTS;
        let restoredHistory: { history: HistoryEntry[]; currentIndex: number } | null = null;
        const activePhotoId = photoId || canonicalPhotoId;
        if (activePhotoId && !isNaN(Number(activePhotoId))) {
          try {
            const res = await fetch(`${API_BASE}/api/v1/photos/${activePhotoId}/metadata`);
            if (res.ok) {
              const data = await res.json();
              if (data.adjustments) {
                initialAdjustments = data.adjustments;
              }
            }
          } catch (e) {
            console.error('[useEditingHistory] Failed to fetch initial photo adjustments:', e);
          }

          // A stored undo/redo stack wins over the single "original" entry: it
          // already ends with the adjustments that produced the current image.
          try {
            const res = await fetch(`${API_BASE}/api/v1/photos/${activePhotoId}/history`);
            if (res.ok) {
              const data = await res.json();
              if (data?.stored) {
                restoredHistory = deserializeHistory(data, latestSrcRef.current);
              }
            }
          } catch (e) {
            console.error('[useEditingHistory] Failed to fetch photo edit history:', e);
          }
        }

        if (runId !== initRunIdRef.current) return;

        // Guard: Do not overwrite if user already made edits while metadata was fetching
        const hasUserEdits = stateRef.current.history.length > 1 ||
          JSON.stringify(stateRef.current.adjustments) !== JSON.stringify(DEFAULT_ADJUSTMENTS);

        if (hasUserEdits) {
          console.warn('[useEditingHistory] Skipping initial-adjustments fetch — user edits already exist in progress.');
          return;
        }

        if (restoredHistory) {
          const { history: restored, currentIndex } = restoredHistory;
          const active = restored[currentIndex] ?? restored[restored.length - 1];
          initialAdjustmentsRef.current = active.adjustments;

          isRestoringHistory.current = true;
          setHistory(restored);
          setCurrentHistoryIndex(currentIndex);
          setCurrentImageSrc(prev => prev.startsWith('blob:') ? prev : active.imageSrc);
          setAdjustments({ ...active.adjustments });
          setCustomVariables(active.customVariables ? { ...active.customVariables } : {});
          setTotalRotation(active.rotation);
          setStraightenAngle(active.straightenAngle);
          setFlipH(active.flipH);
          setFlipV(active.flipV);
          setAnnotations(active.annotations ? [...active.annotations] : []);

          previousAdjustmentsRef.current = { ...active.adjustments };
          previousRotationRef.current = active.rotation;
          previousStraightenRef.current = active.straightenAngle;
          previousFlipHRef.current = active.flipH;
          previousFlipVRef.current = active.flipV;
          setAnnotationsHistoryPast([]);
          setAnnotationsHistoryFuture([]);
          isRestoringHistory.current = false;

          // The stack came from the server; writing it straight back would
          // bump the sync clock on every open.
          skipNextHistorySave.current = true;
          return;
        }

        initialAdjustmentsRef.current = initialAdjustments;

        const effectiveSrc = latestSrcRef.current;
        const initialEntry = createHistoryEntry(
          'initial',
          'Original image',
          effectiveSrc,
          initialAdjustments,
          0,
          false,
          false,
          0
        );

        isRestoringHistory.current = true;
        setHistory([initialEntry]);
        setCurrentHistoryIndex(0);
        setCurrentImageSrc(prev => prev.startsWith('blob:') ? prev : effectiveSrc);
        setAdjustments(initialAdjustments);
        setCustomVariables({});

        previousAdjustmentsRef.current = { ...initialAdjustments };
        previousRotationRef.current = 0;
        previousStraightenRef.current = 0;
        previousFlipHRef.current = false;
        previousFlipVRef.current = false;
        setAnnotations([]);
        setAnnotationsHistoryPast([]);
        setAnnotationsHistoryFuture([]);

        isRestoringHistory.current = false;
      };

      fetchInitialAdjustments();
    } else {
      // Same photo — URL updated (e.g. background high-res loader finished after ~10s).
      // Keep current adjustments, timeline history, and annotations completely intact!
      console.log(`[useEditingHistory] High-res image upgraded for photo "${canonicalPhotoId}"`);
      setHistory(prev => {
        if (prev.length === 0) return prev;
        const newHistory = [...prev];
        if (newHistory[0]?.type === 'initial') {
          newHistory[0] = { ...newHistory[0], imageSrc: src };
        }
        return newHistory;
      });

      setCurrentImageSrc(prev => prev.startsWith('blob:') ? prev : src);
    }
  }, [src, photoId, setAnnotations, setAnnotationsHistoryPast, setAnnotationsHistoryFuture, setAdjustments, setCurrentHistoryIndex, setCurrentImageSrc, setCustomVariables, setHistory, setTotalRotation, setStraightenAngle, setFlipH, setFlipV, skipNextHistorySave, stateRef, isRestoringHistory, previousAdjustmentsRef, previousRotationRef, previousStraightenRef, previousFlipHRef, previousFlipVRef]);

  return { initialAdjustmentsRef };
}

