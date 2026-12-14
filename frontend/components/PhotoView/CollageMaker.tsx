import React, { useState, useRef, useCallback, useEffect, useMemo } from 'react';
import { motion } from 'framer-motion';
import { X, Download, LayoutGrid, Upload, RotateCw, ZoomIn, ZoomOut } from 'lucide-react';
import { Photo } from '@/types';
import { resolveUrl } from '@/constants';
import { springs } from '@/lib/motion-tokens';
import { SAMPLE_TOOLBOX_PHOTOS } from '../ImageToolbox/sampleImages';

interface CollageLayout {
  id: string;
  name: string;
  slots: { x: number; y: number; w: number; h: number }[];
  minPhotos: number;
  aspectRatio?: number;
}

const LAYOUTS: CollageLayout[] = [
  {
    id: 'instagram',
    name: 'Square Frame',
    slots: [{ x: 0.05, y: 0.05, w: 0.9, h: 0.9 }],
    minPhotos: 1,
    aspectRatio: 1,
  },
  {
    id: '2-up',
    name: '2-Up Vertical',
    slots: [
      { x: 0, y: 0, w: 0.5, h: 1 },
      { x: 0.5, y: 0, w: 0.5, h: 1 },
    ],
    minPhotos: 2,
    aspectRatio: 1,
  },
  {
    id: '2-up-horizontal',
    name: '2-Up Horizontal',
    slots: [
      { x: 0, y: 0, w: 1, h: 0.5 },
      { x: 0, y: 0.5, w: 1, h: 0.5 },
    ],
    minPhotos: 2,
    aspectRatio: 1,
  },
  {
    id: 'diptych-wide',
    name: 'Wide Diptych',
    slots: [
      { x: 0, y: 0, w: 0.5, h: 1 },
      { x: 0.5, y: 0, w: 0.5, h: 1 },
    ],
    minPhotos: 2,
    aspectRatio: 3 / 2,
  },
  {
    id: '3-up',
    name: '3-Up Hero',
    slots: [
      { x: 0, y: 0, w: 0.6, h: 1 },
      { x: 0.6, y: 0, w: 0.4, h: 0.5 },
      { x: 0.6, y: 0.5, w: 0.4, h: 0.5 },
    ],
    minPhotos: 3,
    aspectRatio: 1,
  },
  {
    id: '3-up-triptych',
    name: 'Triptych',
    slots: [
      { x: 0, y: 0, w: 0.333, h: 1 },
      { x: 0.333, y: 0, w: 0.334, h: 1 },
      { x: 0.667, y: 0, w: 0.333, h: 1 },
    ],
    minPhotos: 3,
    aspectRatio: 3 / 2,
  },
  {
    id: '3-up-rows',
    name: '3-Up Rows',
    slots: [
      { x: 0, y: 0, w: 1, h: 0.333 },
      { x: 0, y: 0.333, w: 1, h: 0.334 },
      { x: 0, y: 0.667, w: 1, h: 0.333 },
    ],
    minPhotos: 3,
    aspectRatio: 4 / 5,
  },
  {
    id: '4-grid',
    name: '4-Grid',
    slots: [
      { x: 0, y: 0, w: 0.5, h: 0.5 },
      { x: 0.5, y: 0, w: 0.5, h: 0.5 },
      { x: 0, y: 0.5, w: 0.5, h: 0.5 },
      { x: 0.5, y: 0.5, w: 0.5, h: 0.5 },
    ],
    minPhotos: 4,
    aspectRatio: 1,
  },
  {
    id: '4-hero-top',
    name: 'Hero + 3',
    slots: [
      { x: 0, y: 0, w: 1, h: 0.62 },
      { x: 0, y: 0.62, w: 0.333, h: 0.38 },
      { x: 0.333, y: 0.62, w: 0.334, h: 0.38 },
      { x: 0.667, y: 0.62, w: 0.333, h: 0.38 },
    ],
    minPhotos: 4,
    aspectRatio: 1,
  },
  {
    id: '4-bento',
    name: 'Bento Quartet',
    slots: [
      { x: 0, y: 0, w: 0.6, h: 0.55 },
      { x: 0.6, y: 0, w: 0.4, h: 0.45 },
      { x: 0, y: 0.55, w: 0.4, h: 0.45 },
      { x: 0.4, y: 0.55, w: 0.6, h: 0.45 },
    ],
    minPhotos: 4,
    aspectRatio: 1,
  },
  {
    id: '5-up',
    name: '5-Up Mosaic',
    slots: [
      { x: 0, y: 0, w: 0.6, h: 0.6 },
      { x: 0.6, y: 0, w: 0.4, h: 0.3 },
      { x: 0.6, y: 0.3, w: 0.4, h: 0.3 },
      { x: 0, y: 0.6, w: 0.5, h: 0.4 },
      { x: 0.5, y: 0.6, w: 0.5, h: 0.4 },
    ],
    minPhotos: 5,
    aspectRatio: 1,
  },
  {
    id: '5-center-focus',
    name: 'Center Focus',
    slots: [
      { x: 0, y: 0, w: 0.28, h: 0.5 },
      { x: 0, y: 0.5, w: 0.28, h: 0.5 },
      { x: 0.28, y: 0, w: 0.44, h: 1 },
      { x: 0.72, y: 0, w: 0.28, h: 0.5 },
      { x: 0.72, y: 0.5, w: 0.28, h: 0.5 },
    ],
    minPhotos: 5,
    aspectRatio: 4 / 3,
  },
  {
    id: '6-grid',
    name: '6-Grid',
    slots: [
      { x: 0, y: 0, w: 0.333, h: 0.5 },
      { x: 0.333, y: 0, w: 0.334, h: 0.5 },
      { x: 0.667, y: 0, w: 0.333, h: 0.5 },
      { x: 0, y: 0.5, w: 0.333, h: 0.5 },
      { x: 0.333, y: 0.5, w: 0.334, h: 0.5 },
      { x: 0.667, y: 0.5, w: 0.333, h: 0.5 },
    ],
    minPhotos: 6,
    aspectRatio: 3 / 2,
  },
  {
    id: '6-editorial',
    name: 'Editorial 6',
    slots: [
      { x: 0, y: 0, w: 0.5, h: 0.5 },
      { x: 0.5, y: 0, w: 0.25, h: 0.25 },
      { x: 0.75, y: 0, w: 0.25, h: 0.25 },
      { x: 0.5, y: 0.25, w: 0.5, h: 0.25 },
      { x: 0, y: 0.5, w: 0.4, h: 0.5 },
      { x: 0.4, y: 0.5, w: 0.6, h: 0.5 },
    ],
    minPhotos: 6,
    aspectRatio: 1,
  },
  {
    id: '9-grid',
    name: '9-Grid Contact',
    slots: [
      { x: 0, y: 0, w: 0.333, h: 0.333 },
      { x: 0.333, y: 0, w: 0.334, h: 0.333 },
      { x: 0.667, y: 0, w: 0.333, h: 0.333 },
      { x: 0, y: 0.333, w: 0.333, h: 0.334 },
      { x: 0.333, y: 0.333, w: 0.334, h: 0.334 },
      { x: 0.667, y: 0.333, w: 0.333, h: 0.334 },
      { x: 0, y: 0.667, w: 0.333, h: 0.333 },
      { x: 0.333, y: 0.667, w: 0.334, h: 0.333 },
      { x: 0.667, y: 0.667, w: 0.333, h: 0.333 },
    ],
    minPhotos: 7,
    aspectRatio: 1,
  },
];

interface CollageMakerProps {
  photos: Photo[];
  isOpen: boolean;
  onClose: () => void;
}

interface SlotTransform {
  rotation: number;
  zoom: number;
  panX: number;
  panY: number;
}

const DEFAULT_SLOT_TRANSFORM: SlotTransform = { rotation: 0, zoom: 1, panX: 0, panY: 0 };
const LONG_PRESS_MS = 350;

const clamp = (value: number, min: number, max: number) => Math.min(Math.max(value, min), max);

/**
 * drawImageInSlot - Draws an image cover-fitted into a slot with zoom, pan, rotation, and rounded corners.
 */
const drawImageInSlot = (
  ctx: CanvasRenderingContext2D,
  img: HTMLImageElement,
  x: number,
  y: number,
  w: number,
  h: number,
  transform: SlotTransform,
  roundCorners: boolean,
) => {
  ctx.save();
  if (roundCorners) {
    const r = Math.min(w, h) * 0.05;
    ctx.beginPath();
    ctx.roundRect(x, y, w, h, r);
    ctx.clip();
  } else {
    ctx.beginPath();
    ctx.rect(x, y, w, h);
    ctx.clip();
  }

  const rotationDeg = transform.rotation;
  const zoom = clamp(transform.zoom, 1, 3);
  const swapped = rotationDeg % 180 !== 0;
  const drawW = swapped ? h : w;
  const drawH = swapped ? w : h;
  const imgRatio = img.naturalWidth / Math.max(img.naturalHeight, 1);
  const slotRatio = drawW / Math.max(drawH, 1);

  let baseSw = img.naturalWidth;
  let baseSh = img.naturalHeight;

  if (imgRatio > slotRatio) {
    baseSw = img.naturalHeight * slotRatio;
  } else {
    baseSh = img.naturalWidth / slotRatio;
  }

  const sw = baseSw / zoom;
  const sh = baseSh / zoom;
  const maxPanX = Math.max(0, (img.naturalWidth - sw) / 2);
  const maxPanY = Math.max(0, (img.naturalHeight - sh) / 2);
  const centerX = img.naturalWidth / 2 - clamp(transform.panX, -1, 1) * maxPanX;
  const centerY = img.naturalHeight / 2 - clamp(transform.panY, -1, 1) * maxPanY;
  const sx = clamp(centerX - sw / 2, 0, Math.max(0, img.naturalWidth - sw));
  const sy = clamp(centerY - sh / 2, 0, Math.max(0, img.naturalHeight - sh));

  ctx.translate(x + w / 2, y + h / 2);
  if (rotationDeg !== 0) {
    ctx.rotate((rotationDeg * Math.PI) / 180);
  }
  ctx.drawImage(img, sx, sy, sw, sh, -drawW / 2, -drawH / 2, drawW, drawH);
  ctx.restore();
};

/**
 * CollageMaker - Renders collage maker.
 */
export const CollageMaker: React.FC<CollageMakerProps> = ({ photos, isOpen, onClose }) => {
  const [selectedLayout, setSelectedLayout] = useState<CollageLayout>(LAYOUTS[7]); // 4-Grid default
  const [gap, setGap] = useState(4);
  const [bgColor, setBgColor] = useState('#000000');
  const [roundCorners, setRoundCorners] = useState(false);
  const [exportFormat, setExportFormat] = useState<'jpeg' | 'png'>('jpeg');
  const [jpegQuality, setJpegQuality] = useState(92);
  const [estimatedSize, setEstimatedSize] = useState<string | null>(null);
  const [comparisonUrl, setComparisonUrl] = useState<string | null>(null);
  const [importedPhotos, setImportedPhotos] = useState<Photo[]>([]);
  const [photoSlots, setPhotoSlots] = useState<(Photo | null)[]>([]);
  const [slotTransforms, setSlotTransforms] = useState<SlotTransform[]>([]);
  const [activeSlotIndex, setActiveSlotIndex] = useState<number>(0);
  const [swapSourceSlot, setSwapSourceSlot] = useState<number | null>(null);
  const [isDraggingFiles, setIsDraggingFiles] = useState(false);
  const [isExporting, setIsExporting] = useState(false);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const previewRef = useRef<HTMLDivElement>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const importedBlobUrlsRef = useRef<string[]>([]);
  const longPressTimerRef = useRef<number | null>(null);
  const suppressSlotClickRef = useRef<number | null>(null);
  const panStateRef = useRef<{
    slotIdx: number;
    startX: number;
    startY: number;
    startPanX: number;
    startPanY: number;
    moved: boolean;
    slotW: number;
    slotH: number;
  } | null>(null);

  const availablePhotos = useMemo(() => {
    const base = photos.length > 0 ? photos : SAMPLE_TOOLBOX_PHOTOS;
    return [...importedPhotos, ...base];
  }, [importedPhotos, photos]);

  importedBlobUrlsRef.current = importedPhotos
    .map(p => p.url)
    .filter((u): u is string => !!u && u.startsWith('blob:'));

  useEffect(() => {
    return () => {
      importedBlobUrlsRef.current.forEach(url => URL.revokeObjectURL(url));
      if (longPressTimerRef.current !== null) {
        window.clearTimeout(longPressTimerRef.current);
      }
    };
  }, []);

  useEffect(() => {
    if (isOpen) {
      const slots: (Photo | null)[] = selectedLayout.slots.map((_, i) =>
        i < availablePhotos.length ? availablePhotos[i] : null
      );
      setPhotoSlots(slots);
      setSlotTransforms(selectedLayout.slots.map(() => ({ ...DEFAULT_SLOT_TRANSFORM })));
      setActiveSlotIndex(0);
      setSwapSourceSlot(null);
    }
  }, [isOpen, photos, selectedLayout]); // eslint-disable-line react-hooks/exhaustive-deps

  const importImageFiles = useCallback(
    (fileList: FileList | null, targetSlotIndex?: number) => {
      if (!fileList || fileList.length === 0) return;
      const added: Photo[] = Array.from(fileList)
        .filter(f => f.type.startsWith('image/'))
        .map((file, idx) => {
          const url = URL.createObjectURL(file);
          return {
            id: `collage-import-${Date.now()}-${idx}`,
            uuid: `collage-import-${Date.now()}-${idx}`,
            url,
            path: url,
            width: 0,
            height: 0,
            aspect_ratio: 1,
            date: new Date().toISOString(),
            filename: file.name,
            isFavorite: false,
          };
        });

      if (added.length === 0) return;
      setImportedPhotos(prev => [...added, ...prev]);
      setPhotoSlots(prev => {
        const next = [...prev];
        const startIdx = targetSlotIndex ?? 0;
        added.forEach((photo, idx) => {
          const slotIdx = (startIdx + idx) % selectedLayout.slots.length;
          next[slotIdx] = photo;
        });
        return next;
      });
      setSlotTransforms(prev => {
        const next = [...prev];
        const startIdx = targetSlotIndex ?? 0;
        added.forEach((_, idx) => {
          const slotIdx = (startIdx + idx) % selectedLayout.slots.length;
          next[slotIdx] = { ...DEFAULT_SLOT_TRANSFORM };
        });
        return next;
      });
    },
    [selectedLayout.slots.length],
  );

  const handleSwapSlots = useCallback((fromIdx: number, toIdx: number) => {
    if (fromIdx === toIdx) return;
    setPhotoSlots(prev => {
      const next = [...prev];
      const temp = next[fromIdx] ?? null;
      next[fromIdx] = next[toIdx] ?? null;
      next[toIdx] = temp;
      return next;
    });
    setSlotTransforms(prev => {
      const next = [...prev];
      const temp = next[fromIdx] ?? { ...DEFAULT_SLOT_TRANSFORM };
      next[fromIdx] = next[toIdx] ?? { ...DEFAULT_SLOT_TRANSFORM };
      next[toIdx] = temp;
      return next;
    });
  }, []);

  const updateSlotTransform = useCallback(
    (slotIdx: number, updater: (prev: SlotTransform) => SlotTransform) => {
      setSlotTransforms(prev => {
        const next = [...prev];
        const current = next[slotIdx] ?? { ...DEFAULT_SLOT_TRANSFORM };
        next[slotIdx] = updater(current);
        return next;
      });
    },
    [],
  );

  const handleRotateSlot = useCallback(
    (slotIdx: number) => {
      updateSlotTransform(slotIdx, prev => ({
        ...prev,
        rotation: (prev.rotation + 90) % 360,
      }));
    },
    [updateSlotTransform],
  );

  const handleZoomSlot = useCallback(
    (slotIdx: number, nextZoom: number) => {
      updateSlotTransform(slotIdx, prev => ({
        ...prev,
        zoom: clamp(Number(nextZoom.toFixed(2)), 1, 3),
      }));
    },
    [updateSlotTransform],
  );

  const clearLongPressTimer = useCallback(() => {
    if (longPressTimerRef.current !== null) {
      window.clearTimeout(longPressTimerRef.current);
      longPressTimerRef.current = null;
    }
  }, []);

  /**
   * drawCanvas - Performs draw canvas.
   */
  const drawCanvas = useCallback(async (canvas: HTMLCanvasElement, scale: number) => {
    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    const aspect = selectedLayout.aspectRatio ?? 1;
    const width = 2000 * scale;
    const height = Math.round((2000 / aspect) * scale);
    canvas.width = width;
    canvas.height = height;

    ctx.fillStyle = bgColor;
    ctx.fillRect(0, 0, width, height);

    const gapPx = gap * scale;

    for (let i = 0; i < selectedLayout.slots.length; i++) {
      const slot = selectedLayout.slots[i];
      const photo = photoSlots[i];
      if (!photo) continue;

      const x = slot.x * width + gapPx / 2;
      const y = slot.y * height + gapPx / 2;
      const w = slot.w * width - gapPx;
      const h = slot.h * height - gapPx;

      if (w <= 0 || h <= 0) continue;

      await new Promise<void>((resolve) => {
        const img = new Image();
        img.crossOrigin = 'anonymous';
        img.onload = () => {
          drawImageInSlot(
            ctx,
            img,
            x,
            y,
            w,
            h,
            slotTransforms[i] ?? DEFAULT_SLOT_TRANSFORM,
            roundCorners,
          );
          resolve();
        };
        img.onerror = () => resolve();
        img.src = resolveUrl(photo.url);
      });
    }
  }, [selectedLayout, photoSlots, slotTransforms, gap, bgColor, roundCorners]);

  /**
   * handleExport - Handles export.
   */
  const handleExport = useCallback(async () => {
    const canvas = canvasRef.current;
    if (!canvas) return;

    setIsExporting(true);
    try {
      await drawCanvas(canvas, 1);
      canvas.toBlob((blob) => {
        if (!blob) return;
        const url = URL.createObjectURL(blob);
        const a = document.createElement('a');
        a.href = url;
        a.download = `collage.${exportFormat}`;
        a.click();
        URL.revokeObjectURL(url);
        setIsExporting(false);
      }, `image/${exportFormat}`, exportFormat === 'jpeg' ? jpegQuality / 100 : undefined);
    } catch {
      setIsExporting(false);
    }
  }, [drawCanvas, exportFormat, jpegQuality]);

  // Estimate file size + comparison when quality changes (JPEG only)
  const estimateTimerRef = useRef<ReturnType<typeof setTimeout>>();
  const [comparisonOriginal, setComparisonOriginal] = useState<string | null>(null);
  useEffect(() => {
    if (exportFormat !== 'jpeg') { setComparisonOriginal(null); setComparisonUrl(null); return; }
    let cancelled = false;
    estimateTimerRef.current = setTimeout(async () => {
      try {
        const offscreen = document.createElement('canvas');
        await drawCanvas(offscreen, 0.5); // half-scale for fast estimate
        // Generate original (100%) preview
        offscreen.toBlob((origBlob) => {
          if (cancelled || !origBlob) return;
          const origUrl = URL.createObjectURL(origBlob);
          setComparisonOriginal(prev => { if (prev) URL.revokeObjectURL(prev); return origUrl; });
        }, 'image/jpeg', 1.0);
        // Generate compressed preview + size estimate
        offscreen.toBlob((blob) => {
          if (cancelled || !blob) return;
          const kb = blob.size / 1024;
          setEstimatedSize(kb >= 1024 ? `~${(kb / 1024).toFixed(1)} MB` : `~${Math.round(kb)} KB`);
          const url = URL.createObjectURL(blob);
          setComparisonUrl(prev => { if (prev) URL.revokeObjectURL(prev); return url; });
        }, 'image/jpeg', jpegQuality / 100);
      } catch { /* ignore */ }
    }, 300);
    return () => { cancelled = true; clearTimeout(estimateTimerRef.current); };
  }, [jpegQuality, exportFormat, drawCanvas]);

  /**
   * renderPreview - Performs render preview.
   */
  const renderPreview = useCallback(() => {
    if (!previewRef.current) return;
    const container = previewRef.current;
    const rect = container.getBoundingClientRect();
    const canvas = document.createElement('canvas');
    canvas.width = rect.width * 2;
    canvas.height = rect.height * 2;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    ctx.fillStyle = bgColor;
    ctx.fillRect(0, 0, canvas.width, canvas.height);

    const gapPx = gap * 2;

    let loaded = 0;
    const total = photoSlots.filter(Boolean).length;
    if (total === 0) return;

    /**
     * drawSlot - Performs draw slot.
     */
    const drawSlot = (i: number) => {
      const slot = selectedLayout.slots[i];
      const photo = photoSlots[i];
      if (!photo) { loaded++; if (loaded >= total) commit(); return; }

      const x = slot.x * canvas.width + gapPx / 2;
      const y = slot.y * canvas.height + gapPx / 2;
      const w = slot.w * canvas.width - gapPx;
      const h = slot.h * canvas.height - gapPx;
      if (w <= 0 || h <= 0) { loaded++; if (loaded >= total) commit(); return; }

      const img = new Image();
      img.crossOrigin = 'anonymous';
      img.onload = () => {
        drawImageInSlot(ctx, img, x, y, w, h, slotTransforms[i] ?? DEFAULT_SLOT_TRANSFORM, roundCorners);
        loaded++;
        if (loaded >= total) commit();
      };
      img.onerror = () => { loaded++; if (loaded >= total) commit(); };
      img.src = resolveUrl(photo.url);
    };

    /**
     * commit - Performs commit.
     */
    const commit = () => {
      const existing = container.querySelector('canvas');
      if (existing) existing.remove();
      const display = document.createElement('canvas');
      display.width = canvas.width;
      display.height = canvas.height;
      display.style.width = '100%';
      display.style.height = '100%';
      display.style.borderRadius = '12px';
      const dCtx = display.getContext('2d');
      if (dCtx) dCtx.drawImage(canvas, 0, 0);
      container.appendChild(display);
    };

    for (let i = 0; i < selectedLayout.slots.length; i++) {
      drawSlot(i);
    }
  }, [selectedLayout, photoSlots, slotTransforms, gap, bgColor, roundCorners]);

  useEffect(() => {
    if (!isOpen) return;
    const timer = setTimeout(renderPreview, 100);
    return () => clearTimeout(timer);
  }, [isOpen, renderPreview]);

  // Cleanup comparison URLs on unmount
  useEffect(() => {
    return () => {
      if (comparisonUrl) URL.revokeObjectURL(comparisonUrl);
      if (comparisonOriginal) URL.revokeObjectURL(comparisonOriginal);
    };
  }, [comparisonUrl, comparisonOriginal]);

  if (!isOpen) return null;

  return (
    <motion.div
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
      exit={{ opacity: 0 }}
      className="fixed inset-0 z-[100] bg-black/80 flex items-center justify-center"
    >
      <motion.div
        initial={{ scale: 0.95, opacity: 0 }}
        animate={{ scale: 1, opacity: 1 }}
        exit={{ scale: 0.95, opacity: 0 }}
        transition={springs.gentle}
        className="relative w-full max-w-5xl h-[85vh] mx-4 flex flex-col bg-surface border border-border rounded-xl overflow-hidden"
      >
        <div className="flex items-center justify-between px-6 py-4 border-b border-border">
          <div className="flex items-center gap-3">
            <LayoutGrid size={20} className="text-primary" />
            <h2 className="text-lg font-bold text-white">Collage Maker</h2>
            <span className="text-sm text-[#666666]">{availablePhotos.length} photos</span>
          </div>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() => fileInputRef.current?.click()}
              className="inline-flex items-center gap-2 px-3 py-1.5 rounded-lg bg-white/10 hover:bg-white/20 text-xs font-medium text-white transition-colors"
            >
              <Upload size={14} />
              <span>Import Images</span>
            </button>
            <input
              ref={fileInputRef}
              type="file"
              accept="image/*"
              multiple
              onChange={(e) => {
                importImageFiles(e.target.files);
                e.target.value = '';
              }}
              className="hidden"
            />
            <button onClick={onClose} className="p-2 hover:bg-surfaceHover rounded-full text-gray-400 hover:text-white transition-colors">
              <X size={20} />
            </button>
          </div>
        </div>

        <div className="flex flex-1 min-h-0">
          <div className="w-72 border-r border-border p-4 flex flex-col gap-4 overflow-y-auto custom-scrollbar">
            <div>
              <label className="text-xs font-semibold text-[#666666] mb-3 block">Layout Templates ({LAYOUTS.length})</label>
              <div className="grid grid-cols-2 gap-2">
                {LAYOUTS.map((layout) => {
                  const available = layout.minPhotos <= availablePhotos.length;
                  return (
                    <button
                      key={layout.id}
                      disabled={!available}
                      onClick={() => setSelectedLayout(layout)}
                      className={`relative p-2 rounded-lg border transition-colors 150ms ease, border-color 150ms ease, background-color 150ms ease ${
                        selectedLayout.id === layout.id
                          ? 'border-primary bg-primary/10'
                          : available
                            ? 'border-border hover:border-white/20 bg-white/5'
                            : 'border-border bg-white/5 opacity-40 cursor-not-allowed'
                      }`}
                    >
                      <div className="aspect-square relative">
                        {layout.slots.map((slot, i) => (
                          <div
                            key={i}
                            className={`absolute ${selectedLayout.id === layout.id ? 'bg-primary/40' : 'bg-white/20'}`}
                            style={{
                              left: `${slot.x * 100}%`,
                              top: `${slot.y * 100}%`,
                              width: `${slot.w * 100}%`,
                              height: `${slot.h * 100}%`,
                              borderRadius: '3px',
                              margin: '1px',
                            }}
                          />
                        ))}
                      </div>
                      <p className="text-[10px] text-[#666666] mt-1 text-center font-medium">{layout.name}</p>
                    </button>
                  );
                })}
              </div>
            </div>

            <div>
              <label className="text-xs font-semibold text-[#666666] mb-2 block">
                Gap: {gap}px
              </label>
              <input
                type="range"
                min={2}
                max={20}
                value={gap}
                onChange={(e) => setGap(Number(e.target.value))}
                className="w-full accent-primary"
              />
            </div>

            <div>
              <label className="text-xs font-semibold text-[#666666] mb-2 block">Background</label>
              <div className="flex gap-2">
                {[{ color: '#000000', label: 'Black' }, { color: '#ffffff', label: 'White' }, { color: '#1a1a2e', label: 'Navy' }].map(({ color, label }) => (
                  <button
                    key={color}
                    onClick={() => setBgColor(color)}
                    className={`w-8 h-8 rounded-lg border-2 transition-colors 150ms ease, border-color 150ms ease, transform 150ms cubic-bezier(0.23, 1, 0.32, 1) ${
                      bgColor === color ? 'border-primary scale-110' : 'border-border hover:border-white/30'
                    }`}
                    style={{ backgroundColor: color }}
                    title={label}
                  />
                ))}
                <label className="w-8 h-8 rounded-lg border-2 border-border hover:border-white/30 cursor-pointer flex items-center justify-center overflow-hidden">
                  <input
                    type="color"
                    value={bgColor}
                    onChange={(e) => setBgColor(e.target.value)}
                    className="sr-only"
                  />
                  <div className="w-6 h-6 rounded" style={{ background: `conic-gradient(red, yellow, lime, aqua, blue, magenta, red)` }} />
                </label>
              </div>
            </div>

            <div className="flex items-center justify-between">
              <label className="text-xs font-semibold text-[#666666]">Round Corners</label>
              <button
                onClick={() => setRoundCorners(!roundCorners)}
                className={`w-10 h-6 rounded-full transition-colors 150ms ease, background-color 150ms ease ${
                  roundCorners ? 'bg-primary' : 'bg-white/10'
                }`}
              >
                <motion.div
                  className="w-5 h-5 bg-white rounded-full shadow-sm"
                  animate={{ x: roundCorners ? 18 : 2 }}
                  transition={springs.snappy}
                />
              </button>
            </div>

            <div>
              <div className="flex items-center justify-between mb-2">
                <label className="text-xs font-semibold text-[#666666]">Format</label>
                <span className="text-[10px] text-[#999999] font-mono">
                  {2000}×{Math.round(2000 / (selectedLayout.aspectRatio ?? 1))}px
                </span>
              </div>
              <div className="flex gap-2">
                {(['jpeg', 'png'] as const).map((fmt) => (
                  <button
                    key={fmt}
                    onClick={() => setExportFormat(fmt)}
                    className={`flex-1 py-2 rounded-lg text-sm font-semibold transition-colors 150ms ease, background-color 150ms ease ${
                      exportFormat === fmt
                        ? 'bg-[#2563eb] text-white'
                        : 'bg-white/5 text-[#666666] hover:bg-white/10'
                    }`}
                  >
                    {fmt.toUpperCase()}
                  </button>
                ))}
              </div>
              {exportFormat === 'jpeg' && (
                <div className="mt-3">
                  <div className="flex items-center justify-between mb-2">
                    <label className="text-xs font-semibold text-[#666666]">
                      Quality: {jpegQuality}%
                    </label>
                    {estimatedSize && (
                      <span className="text-[10px] text-[#999999] font-mono">{estimatedSize}</span>
                    )}
                  </div>
                  <input
                    type="range"
                    min={10}
                    max={100}
                    value={jpegQuality}
                    onChange={(e) => setJpegQuality(Number(e.target.value))}
                    className="w-full accent-[#2563eb]"
                  />
                  <div className="flex justify-between text-[10px] text-[#666666] mt-1">
                    <span>Smaller file</span>
                    <span>Higher quality</span>
                  </div>

                  {/* Side-by-side comparison */}
                  {comparisonOriginal && comparisonUrl && (
                    <div className="mt-3 border-t border-white/10 pt-3">
                      <p className="text-[10px] font-semibold text-[#666666] mb-2">Quality Preview</p>
                      <div className="grid grid-cols-2 gap-2">
                        <div className="relative">
                          <div className="aspect-video bg-neutral-900 rounded-lg overflow-hidden border border-white/10">
                            <img src={comparisonOriginal} alt="Original quality" className="w-full h-full object-cover" />
                          </div>
                          <span className="absolute top-1.5 left-1.5 text-[9px] font-bold px-1.5 py-0.5 rounded bg-black/70 text-white/80">100%</span>
                        </div>
                        <div className="relative">
                          <div className="aspect-video bg-neutral-900 rounded-lg overflow-hidden border border-white/10">
                            <img src={comparisonUrl} alt={`${jpegQuality}% quality`} className="w-full h-full object-cover" />
                          </div>
                          <span className="absolute top-1.5 left-1.5 text-[9px] font-bold px-1.5 py-0.5 rounded bg-black/70 text-[#2563eb]">{jpegQuality}%</span>
                        </div>
                      </div>
                    </div>
                  )}
                </div>
              )}
            </div>

            <div className="mt-auto pt-4">
              <button
                onClick={handleExport}
                disabled={isExporting || photoSlots.every(s => !s)}
                className="w-full py-3 flex items-center justify-center gap-2 text-sm font-bold text-white bg-[#2563eb] hover:bg-[#1d4ed8] rounded-md transition-colors disabled:opacity-40 disabled:cursor-not-allowed"
              >
                <Download size={16} />
                {isExporting ? 'Exporting...' : 'Export Collage'}
              </button>
            </div>
          </div>

          <div
            className="flex-1 flex flex-col items-center justify-center p-8 bg-black/20 relative"
            onDragOver={(e) => {
              if (e.dataTransfer?.types?.includes('Files')) {
                e.preventDefault();
                setIsDraggingFiles(true);
              }
            }}
            onDragLeave={(e) => {
              if (e.currentTarget.contains(e.relatedTarget as Node)) return;
              setIsDraggingFiles(false);
            }}
            onDrop={(e) => {
              if (e.dataTransfer?.files?.length) {
                e.preventDefault();
                setIsDraggingFiles(false);
                importImageFiles(e.dataTransfer.files);
              }
            }}
            onMouseMove={(e) => {
              const pan = panStateRef.current;
              if (!pan) return;
              const dx = e.clientX - pan.startX;
              const dy = e.clientY - pan.startY;
              if (!pan.moved && Math.hypot(dx, dy) > 4) {
                pan.moved = true;
                clearLongPressTimer();
              }
              if (pan.moved) {
                const normDx = (dx / Math.max(pan.slotW, 1)) * 2;
                const normDy = (dy / Math.max(pan.slotH, 1)) * 2;
                updateSlotTransform(pan.slotIdx, prev => ({
                  ...prev,
                  panX: clamp(pan.startPanX + normDx, -1, 1),
                  panY: clamp(pan.startPanY + normDy, -1, 1),
                }));
              }
            }}
            onMouseUp={() => {
              clearLongPressTimer();
              if (panStateRef.current?.moved) {
                suppressSlotClickRef.current = panStateRef.current.slotIdx;
              }
              panStateRef.current = null;
            }}
            onMouseLeave={() => {
              clearLongPressTimer();
              panStateRef.current = null;
            }}
          >
            <div
              className={`relative w-full max-w-2xl max-h-full bg-black rounded-lg overflow-hidden transition-all ${
                isDraggingFiles ? 'ring-2 ring-primary ring-offset-2 ring-offset-black' : ''
              }`}
              style={{ aspectRatio: String(selectedLayout.aspectRatio ?? 1) }}
            >
              <div ref={previewRef} className="w-full h-full" />

              {/* Interactive Slot Overlays: Drag to pan, Scroll/Controls to zoom, Long-click to swap */}
              {selectedLayout.slots.map((slot, idx) => {
                const hasPhoto = !!photoSlots[idx];
                const isSwapSource = swapSourceSlot === idx;
                const isSwapTarget = swapSourceSlot !== null && swapSourceSlot !== idx;
                const isSelected = activeSlotIndex === idx;
                return (
                  <div
                    key={idx}
                    data-testid={`collage-slot-${idx}`}
                    onMouseDown={(e) => {
                      if (e.button !== 0 || !hasPhoto || swapSourceSlot !== null) return;
                      const rect = e.currentTarget.getBoundingClientRect();
                      const current = slotTransforms[idx] ?? DEFAULT_SLOT_TRANSFORM;
                      panStateRef.current = {
                        slotIdx: idx,
                        startX: e.clientX,
                        startY: e.clientY,
                        startPanX: current.panX,
                        startPanY: current.panY,
                        moved: false,
                        slotW: rect.width || 200,
                        slotH: rect.height || 200,
                      };
                      clearLongPressTimer();
                      longPressTimerRef.current = window.setTimeout(() => {
                        panStateRef.current = null;
                        suppressSlotClickRef.current = idx;
                        setSwapSourceSlot(idx);
                        setActiveSlotIndex(idx);
                      }, LONG_PRESS_MS);
                    }}
                    onClick={() => {
                      if (suppressSlotClickRef.current === idx) {
                        suppressSlotClickRef.current = null;
                        return;
                      }
                      suppressSlotClickRef.current = null;
                      if (swapSourceSlot !== null) {
                        if (swapSourceSlot === idx) {
                          setSwapSourceSlot(null);
                        } else {
                          handleSwapSlots(swapSourceSlot, idx);
                          setSwapSourceSlot(null);
                          setActiveSlotIndex(idx);
                        }
                        return;
                      }
                      setActiveSlotIndex(idx);
                    }}
                    onWheel={(e) => {
                      if (!hasPhoto) return;
                      e.preventDefault();
                      const current = slotTransforms[idx] ?? DEFAULT_SLOT_TRANSFORM;
                      const delta = e.deltaY < 0 ? 0.15 : -0.15;
                      handleZoomSlot(idx, current.zoom + delta);
                    }}
                    onDragOver={(e) => {
                      if (e.dataTransfer?.files?.length) {
                        e.preventDefault();
                      }
                    }}
                    onDrop={(e) => {
                      if (e.dataTransfer?.files?.length) {
                        e.preventDefault();
                        e.stopPropagation();
                        setIsDraggingFiles(false);
                        importImageFiles(e.dataTransfer.files, idx);
                      }
                    }}
                    className={`group absolute select-none transition-all ${
                      isSwapTarget
                        ? 'cursor-pointer bg-primary/15 ring-2 ring-inset ring-primary/60 hover:bg-primary/25'
                        : isSwapSource
                          ? 'cursor-pointer bg-primary/20 ring-2 ring-inset ring-primary'
                          : isSelected && hasPhoto
                            ? 'cursor-grab active:cursor-grabbing ring-1 ring-inset ring-white/50'
                            : hasPhoto
                              ? 'cursor-grab active:cursor-grabbing hover:ring-1 hover:ring-inset hover:ring-white/30'
                              : 'cursor-default'
                    }`}
                    style={{
                      left: `${slot.x * 100}%`,
                      top: `${slot.y * 100}%`,
                      width: `${slot.w * 100}%`,
                      height: `${slot.h * 100}%`,
                    }}
                  >
                    {isSwapSource && (
                      <span className="absolute top-2 left-2 px-2 py-0.5 rounded bg-primary text-white text-[10px] font-semibold shadow">
                        Swap Source
                      </span>
                    )}
                    {isSwapTarget && (
                      <span className="opacity-0 group-hover:opacity-100 absolute top-2 left-2 px-2 py-0.5 rounded bg-black/80 text-white text-[10px] font-medium transition-opacity">
                        Click to swap
                      </span>
                    )}
                    {hasPhoto && swapSourceSlot === null && (
                      <button
                        type="button"
                        onMouseDown={(e) => e.stopPropagation()}
                        onClick={(e) => {
                          e.stopPropagation();
                          handleRotateSlot(idx);
                        }}
                        title={`Rotate slot ${idx + 1} 90°`}
                        className="opacity-0 group-hover:opacity-100 absolute top-2 right-2 p-1.5 rounded-full bg-black/70 hover:bg-black text-white transition-opacity shadow-md"
                      >
                        <RotateCw size={13} />
                      </button>
                    )}
                  </div>
                );
              })}

              {isDraggingFiles && (
                <div className="pointer-events-none absolute inset-0 bg-black/70 flex items-center justify-center z-20">
                  <div className="px-4 py-2 rounded-lg bg-[#1d1b1a] border border-primary text-sm text-white font-medium">
                    Drop images here to add to collage
                  </div>
                </div>
              )}
            </div>

            {/* Active Slot Zoom & Fit Controls */}
            <div className="mt-3 flex flex-wrap items-center justify-center gap-3 text-xs text-[#a8a29e]">
              {swapSourceSlot !== null ? (
                <span className="text-primary font-medium">
                  Swap mode active for Slot {swapSourceSlot + 1} — click another slot to swap, or click Slot {swapSourceSlot + 1} to cancel.
                </span>
              ) : (
                <>
                  <span className="font-mono text-[11px] text-white/80">Slot {activeSlotIndex + 1}</span>
                  <button
                    type="button"
                    onClick={() => handleZoomSlot(activeSlotIndex, (slotTransforms[activeSlotIndex]?.zoom ?? 1) - 0.2)}
                    title="Zoom out"
                    className="p-1 rounded bg-white/5 hover:bg-white/15 text-white transition-colors"
                  >
                    <ZoomOut size={13} />
                  </button>
                  <input
                    type="range"
                    aria-label="Slot zoom"
                    min={1}
                    max={3}
                    step={0.05}
                    value={slotTransforms[activeSlotIndex]?.zoom ?? 1}
                    onChange={(e) => handleZoomSlot(activeSlotIndex, Number(e.target.value))}
                    className="w-28 accent-primary"
                  />
                  <button
                    type="button"
                    onClick={() => handleZoomSlot(activeSlotIndex, (slotTransforms[activeSlotIndex]?.zoom ?? 1) + 0.2)}
                    title="Zoom in"
                    className="p-1 rounded bg-white/5 hover:bg-white/15 text-white transition-colors"
                  >
                    <ZoomIn size={13} />
                  </button>
                  <span className="font-mono text-[11px] w-10 text-center">
                    {(slotTransforms[activeSlotIndex]?.zoom ?? 1).toFixed(1)}×
                  </span>
                  <button
                    type="button"
                    onClick={() =>
                      updateSlotTransform(activeSlotIndex, () => ({ ...DEFAULT_SLOT_TRANSFORM }))
                    }
                    className="px-2 py-0.5 rounded bg-white/5 hover:bg-white/15 text-[11px] text-white/80 transition-colors"
                  >
                    Reset Fit
                  </button>
                  <span className="text-[11px] text-[#78716c]">
                    Drag image to pan · Scroll to zoom · Long-click to swap
                  </span>
                </>
              )}
            </div>
          </div>
        </div>

        <canvas ref={canvasRef} className="hidden" />
      </motion.div>
    </motion.div>
  );
};
