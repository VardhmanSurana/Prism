/**
 * Timeline — Fixed 3-lane linear timeline.
 *
 * Lanes (top to bottom): Text & Stickers (`overlays`), Main Video Spine
 * (magnetic/gapless: drag reorders, edge trims ripple via repack), and
 * Music & Audio (`audio`, free positioning). No add-track, no lock/solo.
 */
import React, { useRef, useCallback, useState, useEffect, useMemo } from 'react';
import { useNLEStore } from '@/store/nleStore';
import { API_BASE } from '@/constants';
import { nextAudioId, nextClipId, nextOverlayId } from '@/store/nle/helpers';
import type { SpineClip } from '@/types/nle';
import { ClipElement, ThumbnailStrip, WaveformBar, type LaneKind } from './components/ClipElement';
import { ToolButton } from './components/ToolButton';
import { formatRulerLabel, getRulerConfig } from './ruler';
import {
  Scissors,
  Snowflake,
  Copy,
  Trash2,
  Bookmark,
  Magnet,
  Download,
  Film,
  Music,
  Type,
  Plus,
  Shuffle,
  VolumeX,
  Volume2,
} from 'lucide-react';

const HEADER_WIDTH = 150;
const RULER_HEIGHT = 24;
const LANE_HEIGHTS: Record<LaneKind, number> = {
  overlays: 36,
  spine: 58,
  audio: 46,
};

type DragState =
  | { kind: 'spine-move'; clipId: string; startMouseX: number; lastTargetIndex: number }
  | {
      kind: 'spine-trim';
      clipId: string;
      side: 'in' | 'out';
      startMouseX: number;
      initialInPoint: number;
      initialOutPoint: number;
      speed: number;
    }
  | {
      kind: 'free';
      lane: 'overlays' | 'audio';
      id: string;
      mode: 'move' | 'trim-in' | 'trim-out';
      startMouseX: number;
      initialStartFrame: number;
      initialDurationFrames: number;
      initialInPoint: number;
      initialOutPoint: number;
      sourceDuration: number;
    };

const basename = (p: string) => p.split('/').pop() || p;

/**
 * TimelinePlayhead - Isolated subscription so playback re-renders one line.
 */
const TimelinePlayhead: React.FC<{ pixelsPerSec: number }> = ({ pixelsPerSec }) => {
  const playheadPosition = useNLEStore((s) => s.playheadPosition);
  const left = playheadPosition * pixelsPerSec;
  return (
    <div
      className="absolute top-0 bottom-0 w-px bg-red-500 z-40 pointer-events-none"
      style={{ left }}
    >
      <div className="absolute -left-[5px] top-0 w-0 h-0 border-l-[5px] border-r-[5px] border-t-[7px] border-l-transparent border-r-transparent border-t-red-500" />
    </div>
  );
};

/**
 * Timeline - Renders timeline.
 */
export const Timeline: React.FC = () => {
  const spine = useNLEStore((s) => s.spine);
  const overlays = useNLEStore((s) => s.overlays);
  const audio = useNLEStore((s) => s.audio);
  const duration = useNLEStore((s) => s.duration);
  const projectFps = useNLEStore((s) => s.projectFps);
  const zoomLevel = useNLEStore((s) => s.zoomLevel);
  const snapEnabled = useNLEStore((s) => s.snapEnabled);
  const selectedItem = useNLEStore((s) => s.selectedItem);
  const bookmarks = useNLEStore((s) => s.bookmarks);

  const seek = useNLEStore((s) => s.seek);
  const selectItem = useNLEStore((s) => s.selectItem);
  const setZoomLevel = useNLEStore((s) => s.setZoomLevel);
  const toggleSnap = useNLEStore((s) => s.toggleSnap);
  const pushHistory = useNLEStore((s) => s.pushHistory);
  const addBookmark = useNLEStore((s) => s.addBookmark);
  const removeBookmark = useNLEStore((s) => s.removeBookmark);
  const setExportDialogOpen = useNLEStore((s) => s.setExportDialogOpen);
  const addOverlayItem = useNLEStore((s) => s.addOverlayItem);
  const addMediaFromLibrary = useNLEStore((s) => s.addMediaFromLibrary);

  const scrollRef = useRef<HTMLDivElement>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const pendingLaneRef = useRef<'spine' | 'audio'>('spine');
  const [containerWidth, setContainerWidth] = useState(800);
  const [dragState, setDragState] = useState<DragState | null>(null);
  const dragStateRef = useRef<DragState | null>(null);
  useEffect(() => {
    dragStateRef.current = dragState;
  }, [dragState]);

  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    setContainerWidth(el.clientWidth);
    el.scrollLeft = useNLEStore.getState().scrollOffset;
    const observer = new ResizeObserver((entries) => {
      for (const entry of entries) setContainerWidth(entry.contentRect.width);
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const pixelsPerSec = zoomLevel;
  const totalWidth = Math.max(duration * pixelsPerSec + 320, containerWidth);
  const rulerConfig = useMemo(
    () => getRulerConfig(pixelsPerSec, projectFps),
    [pixelsPerSec, projectFps],
  );

  const timeAtClientX = useCallback(
    (clientX: number): number => {
      const rect = contentRef.current?.getBoundingClientRect();
      if (!rect) return 0;
      return Math.max(0, (clientX - rect.left) / pixelsPerSec);
    },
    [pixelsPerSec],
  );

  const frameAtClientX = useCallback(
    (clientX: number): number => Math.round(timeAtClientX(clientX) * projectFps),
    [timeAtClientX, projectFps],
  );

  // ---- Drag handling (window-level, initials captured once at dragstart) ----
  useEffect(() => {
    if (!dragState) return;

    const onMove = (e: MouseEvent) => {
      const drag = dragStateRef.current;
      if (!drag) return;
      const state = useNLEStore.getState();
      const fps = state.projectFps || 30;
      const dx = e.clientX - drag.startMouseX;
      const dFrames = Math.round((dx / pixelsPerSec) * fps);

      if (drag.kind === 'spine-move') {
        const clip = state.spine.find((c) => c.id === drag.clipId);
        if (!clip) return;
        const pointerFrame = frameAtClientX(e.clientX);
        const remaining = state.spine.filter((c) => c.id !== drag.clipId);
        let cursor = 0;
        let insertionIndex = remaining.length;
        for (let i = 0; i < remaining.length; i++) {
          const mid = cursor + remaining[i].durationFrames / 2;
          if (pointerFrame < mid) {
            insertionIndex = i;
            break;
          }
          cursor += remaining[i].durationFrames;
        }
        if (insertionIndex !== drag.lastTargetIndex) {
          dragStateRef.current = { ...drag, lastTargetIndex: insertionIndex };
          state.reorderSpineClip(drag.clipId, insertionIndex);
        }
        return;
      }

      if (drag.kind === 'spine-trim') {
        const clip = state.spine.find((c) => c.id === drag.clipId);
        if (!clip || clip.speed === 0) return;
        const deltaSec = (dFrames / fps) * Math.abs(drag.speed || 1);
        if (drag.side === 'in') {
          state.trimSpineClip(drag.clipId, 'in', drag.initialInPoint + deltaSec);
        } else {
          state.trimSpineClip(drag.clipId, 'out', drag.initialOutPoint + deltaSec);
        }
        return;
      }

      // Free-position lanes (overlays / audio)
      if (drag.mode === 'move') {
        const newStart = Math.max(0, drag.initialStartFrame + dFrames);
        if (drag.lane === 'overlays') state.moveOverlayItem(drag.id, newStart);
        else state.moveAudioClip(drag.id, newStart);
        return;
      }
      if (drag.lane === 'overlays') {
        if (drag.mode === 'trim-in') {
          const newStart = Math.min(
            drag.initialStartFrame + drag.initialDurationFrames - 1,
            Math.max(0, drag.initialStartFrame + dFrames),
          );
          state.trimOverlayItem(drag.id, 'in', newStart);
        } else {
          const end = Math.max(
            drag.initialStartFrame + 1,
            drag.initialStartFrame + drag.initialDurationFrames + dFrames,
          );
          state.trimOverlayItem(drag.id, 'out', end);
        }
        return;
      }
      // audio trim
      const minFrames = Math.max(1, Math.round(0.1 * fps));
      if (drag.mode === 'trim-in') {
        const newStart = Math.min(
          drag.initialStartFrame + drag.initialDurationFrames - minFrames,
          Math.max(0, drag.initialStartFrame + dFrames),
        );
        const delta = newStart - drag.initialStartFrame;
        const newIn = Math.min(drag.sourceDuration, Math.max(0, drag.initialInPoint + delta / fps));
        const newOut = Math.max(newIn + minFrames / fps, drag.initialOutPoint);
        state.trimAudioClip(
          drag.id,
          'in',
          newStart,
          Math.max(minFrames, drag.initialDurationFrames - delta),
          newIn,
          newOut,
        );
      } else {
        const newOut = Math.min(
          drag.sourceDuration,
          Math.max(drag.initialInPoint + minFrames / fps, drag.initialOutPoint + dFrames / fps),
        );
        state.trimAudioClip(
          drag.id,
          'out',
          drag.initialStartFrame,
          Math.max(minFrames, Math.round((newOut - drag.initialInPoint) * fps)),
          drag.initialInPoint,
          newOut,
        );
      }
    };

    const onUp = () => setDragState(null);
    window.addEventListener('mousemove', onMove);
    window.addEventListener('mouseup', onUp);
    return () => {
      window.removeEventListener('mousemove', onMove);
      window.removeEventListener('mouseup', onUp);
    };
  }, [dragState, pixelsPerSec, frameAtClientX]);

  const startSpineDrag = (
    clip: SpineClip,
    mode: 'move' | 'trim-in' | 'trim-out',
    mouseX: number,
  ) => {
    if (mode === 'move') {
      const idx = spine.findIndex((c) => c.id === clip.id);
      setDragState({
        kind: 'spine-move',
        clipId: clip.id,
        startMouseX: mouseX,
        lastTargetIndex: idx,
      });
    } else {
      pushHistory();
      setDragState({
        kind: 'spine-trim',
        clipId: clip.id,
        side: mode === 'trim-in' ? 'in' : 'out',
        startMouseX: mouseX,
        initialInPoint: clip.inPoint,
        initialOutPoint: clip.outPoint,
        speed: clip.speed,
      });
    }
  };

  const startFreeDrag = (
    lane: 'overlays' | 'audio',
    id: string,
    mode: 'move' | 'trim-in' | 'trim-out',
    mouseX: number,
  ) => {
    const state = useNLEStore.getState();
    const item =
      lane === 'overlays'
        ? state.overlays.find((o) => o.id === id)
        : state.audio.find((a) => a.id === id);
    if (!item) return;
    if (mode !== 'move') pushHistory();
    const audioItem = lane === 'audio' ? (item as Extract<typeof item, { inPoint: number }>) : null;
    setDragState({
      kind: 'free',
      lane,
      id,
      mode,
      startMouseX: mouseX,
      initialStartFrame: item.startFrame,
      initialDurationFrames: item.durationFrames,
      initialInPoint: audioItem?.inPoint ?? 0,
      initialOutPoint: audioItem?.outPoint ?? 0,
      sourceDuration: audioItem?.sourceDuration ?? 0,
    });
  };

  // ---- Toolbar actions ----
  const selectedSpine =
    selectedItem?.lane === 'spine' ? (spine.find((c) => c.id === selectedItem.id) ?? null) : null;

  const handleSplit = () => {
    if (!selectedSpine) return;
    useNLEStore
      .getState()
      .splitSpineClip(selectedSpine.id, useNLEStore.getState().playheadPosition);
  };

  const handleFreeze = () => {
    if (!selectedSpine) return;
    useNLEStore
      .getState()
      .addFreezeFrame(selectedSpine.id, useNLEStore.getState().playheadPosition);
  };

  const handleDetach = () => {
    if (!selectedSpine) return;
    useNLEStore.getState().detachAudio(selectedSpine.id);
  };

  const handleDelete = () => {
    const state = useNLEStore.getState();
    if (!state.selectedItem) return;
    if (state.selectedItem.lane === 'spine') state.removeSpineClip(state.selectedItem.id);
    else if (state.selectedItem.lane === 'overlays') state.removeOverlayItem(state.selectedItem.id);
    else state.removeAudioClip(state.selectedItem.id);
  };

  const handleDuplicate = () => {
    const state = useNLEStore.getState();
    if (!state.selectedItem) return;
    if (state.selectedItem.lane === 'spine') {
      const idx = state.spine.findIndex((c) => c.id === state.selectedItem!.id);
      const clip = state.spine[idx];
      if (!clip) return;
      const clone: SpineClip = { ...clip, id: nextClipId(), transition: undefined };
      state.addSpineClip(clone, idx + 1);
      selectItem({ lane: 'spine', id: clone.id });
    } else if (state.selectedItem.lane === 'overlays') {
      const item = state.overlays.find((o) => o.id === state.selectedItem!.id);
      if (!item) return;
      const clone = {
        ...item,
        id: nextOverlayId(),
        startFrame: Math.round(state.playheadPosition * state.projectFps),
      };
      state.addOverlayItem(clone);
      selectItem({ lane: 'overlays', id: clone.id });
    } else {
      const clip = state.audio.find((a) => a.id === state.selectedItem!.id);
      if (!clip) return;
      const clone = {
        ...clip,
        id: nextAudioId(),
        startFrame: Math.round(state.playheadPosition * state.projectFps),
      };
      state.addAudioClip(clone);
      selectItem({ lane: 'audio', id: clone.id });
    }
  };

  const handleBookmark = () => {
    const now = useNLEStore.getState().playheadPosition;
    const existing = bookmarks.find((b) => Math.abs(b.time - now) < 0.5);
    if (existing) removeBookmark(existing.id);
    else addBookmark();
  };

  const handleAddText = () => {
    const id = nextOverlayId();
    addOverlayItem({
      id,
      kind: 'text',
      startFrame: Math.round(useNLEStore.getState().playheadPosition * projectFps),
      durationFrames: 5 * projectFps,
      text: 'Text',
      fontSize: 36,
      fontFamily: 'Arial',
      fontColor: '#ffffff',
      x: 0,
      y: 0,
      scale: 1,
      rotation: 0,
      opacity: 1,
    });
    selectItem({ lane: 'overlays', id });
  };

  const openFilePicker = (lane: 'spine' | 'audio') => {
    pendingLaneRef.current = lane;
    fileInputRef.current?.click();
  };

  const handleFiles = async (files: FileList | null) => {
    if (!files || files.length === 0) return;
    for (const file of Array.from(files)) {
      try {
        const formData = new FormData();
        formData.append('file', file);
        const res = await fetch(`${API_BASE}/api/v1/photos/upload`, {
          method: 'POST',
          body: formData,
        });
        if (!res.ok) continue;
        const data = await res.json();
        const photo = data.photo ?? data;
        const type = file.type.startsWith('image/')
          ? 'image'
          : file.type.startsWith('audio/')
            ? 'audio'
            : 'video';
        await addMediaFromLibrary(
          {
            id: photo.id ?? photo.uuid,
            path: photo.path,
            filename: photo.filename ?? file.name,
            duration: photo.duration,
            width: photo.width,
            height: photo.height,
            fps: photo.fps,
            type,
          },
          pendingLaneRef.current,
        );
      } catch (err) {
        console.error('Failed to import file:', err);
      }
    }
  };

  const isSelected = (lane: LaneKind, id: string) =>
    selectedItem?.lane === lane && selectedItem.id === id;

  const laneHeader = (
    lane: LaneKind,
    icon: React.ReactNode,
    label: string,
    count: number,
    onAdd?: () => void,
  ) => (
    <div
      className="flex items-center gap-2 px-3 border-r border-white/10 bg-[#171615] shrink-0"
      style={{ height: LANE_HEIGHTS[lane], width: HEADER_WIDTH }}
    >
      <span className="text-zinc-400">{icon}</span>
      <div className="flex-1 min-w-0">
        <div className="text-zinc-200 text-[11px] font-medium truncate leading-tight">{label}</div>
        <div className="text-zinc-500 text-[9px] leading-tight">
          {count} item{count === 1 ? '' : 's'}
        </div>
      </div>
      {onAdd && (
        <button
          onClick={onAdd}
          title={
            lane === 'audio'
              ? 'Add music'
              : lane === 'overlays'
                ? 'Add text at playhead'
                : 'Add clip'
          }
          className="text-zinc-400 hover:text-[#e5a93c] p-1 rounded-md hover:bg-white/5 transition-colors cursor-pointer"
        >
          <Plus size={14} />
        </button>
      )}
    </div>
  );

  const badge = (text: string, classes: string) => (
    <div className={`text-[8px] px-1 rounded-[2px] leading-tight select-none border ${classes}`}>
      {text}
    </div>
  );

  return (
    <div className="bg-[#151312] border-t border-white/10 shrink-0 select-none flex flex-col">
      {/* Toolbar */}
      <div className="h-10 flex items-center gap-1 px-3 border-b border-white/10 shrink-0">
        <ToolButton title="Split clip at playhead (S)" onClick={handleSplit} active={false}>
          <Scissors size={14} />
        </ToolButton>
        <ToolButton title="Freeze frame (F)" onClick={handleFreeze} active={false}>
          <Snowflake size={14} />
        </ToolButton>
        <ToolButton title="Duplicate selected" onClick={handleDuplicate} active={false}>
          <Copy size={14} />
        </ToolButton>
        <ToolButton title="Detach audio from selected clip" onClick={handleDetach} active={false}>
          <Volume2 size={14} />
        </ToolButton>
        <ToolButton title="Delete selected (Del)" onClick={handleDelete} active={false}>
          <Trash2 size={14} />
        </ToolButton>

        <div className="w-px h-4 bg-white/10 mx-1.5" />

        <ToolButton
          title="Bookmark at playhead"
          onClick={handleBookmark}
          active={bookmarks.some(
            (b) => Math.abs(b.time - useNLEStore.getState().playheadPosition) < 0.5,
          )}
        >
          <Bookmark size={14} />
        </ToolButton>
        <ToolButton title="Toggle snapping" onClick={toggleSnap} active={snapEnabled}>
          <Magnet size={14} />
        </ToolButton>

        <div className="flex-1" />

        <span className="text-zinc-500 text-[10px] font-medium mr-1">Zoom</span>
        <input
          type="range"
          min={10}
          max={400}
          step={1}
          value={zoomLevel}
          onChange={(e) => setZoomLevel(parseInt(e.target.value))}
          className="w-28 accent-[#e5a93c] cursor-pointer"
          title="Timeline zoom (Ctrl+scroll)"
        />
        <span className="text-zinc-500 text-[10px] font-mono tabular-nums w-10">{zoomLevel}%</span>

        <div className="w-px h-4 bg-white/10 mx-1.5" />

        <ToolButton title="Export video" onClick={() => setExportDialogOpen(true)} active={false}>
          <Download size={14} />
        </ToolButton>
      </div>

      <div className="flex min-h-0">
        {/* Lane headers */}
        <div className="flex flex-col shrink-0 z-30 bg-[#171615]">
          <div
            style={{ height: RULER_HEIGHT }}
            className="border-b border-r border-white/10 flex items-center px-3"
          >
            <span className="text-zinc-600 text-[9px] font-mono tabular-nums">
              {duration.toFixed(1)}s
            </span>
          </div>
          {laneHeader(
            'overlays',
            <Type size={14} />,
            'Text & Stickers',
            overlays.length,
            handleAddText,
          )}
          {laneHeader('spine', <Film size={14} />, 'Video Spine', spine.length, () =>
            openFilePicker('spine'),
          )}
          {laneHeader('audio', <Music size={14} />, 'Music & Audio', audio.length, () =>
            openFilePicker('audio'),
          )}
        </div>

        {/* Scrollable lanes */}
        <div
          ref={scrollRef}
          className="flex-1 overflow-x-auto overflow-y-hidden"
          onScroll={(e) => {
            useNLEStore.setState({ scrollOffset: e.currentTarget.scrollLeft });
          }}
          onWheel={(e) => {
            if (e.ctrlKey || e.metaKey) {
              e.preventDefault();
              const factor = e.deltaY < 0 ? 1.1 : 0.9;
              setZoomLevel(Math.round(zoomLevel * factor));
            }
          }}
        >
          <div ref={contentRef} className="relative" style={{ width: totalWidth }}>
            {/* Ruler */}
            <div
              className="relative border-b border-white/10 bg-[#1a1918] cursor-pointer"
              style={{ height: RULER_HEIGHT }}
              onMouseDown={(e) => {
                seek(timeAtClientX(e.clientX));
              }}
            >
              {Array.from({
                length: Math.floor(totalWidth / pixelsPerSec / rulerConfig.tickIntervalSeconds) + 1,
              }).map((_, i) => {
                const t = i * rulerConfig.tickIntervalSeconds;
                const isLabel =
                  Math.abs(
                    t / rulerConfig.labelIntervalSeconds -
                      Math.round(t / rulerConfig.labelIntervalSeconds),
                  ) < 0.001;
                return (
                  <React.Fragment key={i}>
                    <div
                      className={`absolute bottom-0 w-px ${isLabel ? 'h-2.5 bg-white/30' : 'h-1.5 bg-white/15'}`}
                      style={{ left: t * pixelsPerSec }}
                    />
                    {isLabel && (
                      <span
                        className="absolute top-0.5 text-[9px] text-zinc-500 font-mono tabular-nums select-none"
                        style={{ left: t * pixelsPerSec + 3 }}
                      >
                        {formatRulerLabel(t, projectFps)}
                      </span>
                    )}
                  </React.Fragment>
                );
              })}
              {bookmarks.map((bookmark) => (
                <button
                  key={bookmark.id}
                  title={`${bookmark.label} — right-click to remove`}
                  className="absolute top-0 z-20 cursor-pointer"
                  style={{ left: bookmark.time * pixelsPerSec - 5, color: bookmark.color }}
                  onMouseDown={(e) => e.stopPropagation()}
                  onClick={(e) => {
                    e.stopPropagation();
                    seek(bookmark.time);
                  }}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    removeBookmark(bookmark.id);
                  }}
                >
                  <Bookmark size={11} fill="currentColor" />
                </button>
              ))}
            </div>

            {/* Overlays lane */}
            <div
              className="relative border-b border-white/[0.06] bg-[#191817]"
              style={{ height: LANE_HEIGHTS.overlays }}
              onMouseDown={() => selectItem(null)}
            >
              {overlays.map((item) => (
                <ClipElement
                  key={item.id}
                  lane="overlays"
                  label={
                    item.kind === 'sticker'
                      ? `✦ ${item.stickerId ?? 'sticker'}`
                      : item.text || 'Text'
                  }
                  startFrame={item.startFrame}
                  durationFrames={item.durationFrames}
                  pixelsPerSec={pixelsPerSec}
                  fps={projectFps}
                  isSelected={isSelected('overlays', item.id)}
                  isDragging={
                    dragState?.kind === 'free' &&
                    dragState.lane === 'overlays' &&
                    dragState.id === item.id
                  }
                  onSelect={() => selectItem({ lane: 'overlays', id: item.id })}
                  onDragStart={(mode, mouseX) => startFreeDrag('overlays', item.id, mode, mouseX)}
                />
              ))}
              {overlays.length === 0 && (
                <span className="absolute left-3 top-1/2 -translate-y-1/2 text-zinc-600 text-[10px] pointer-events-none">
                  Add titles, captions &amp; stickers
                </span>
              )}
            </div>

            {/* Spine lane */}
            <div
              className="relative border-b border-white/[0.06] bg-[#171615]"
              style={{ height: LANE_HEIGHTS.spine }}
              onMouseDown={() => selectItem(null)}
            >
              {spine.map((clip, idx) => {
                const widthPx = (clip.durationFrames / projectFps) * pixelsPerSec;
                return (
                  <React.Fragment key={clip.id}>
                    <ClipElement
                      lane="spine"
                      label={basename(clip.proxyPath || clip.sourcePath)}
                      startFrame={clip.startFrame}
                      durationFrames={clip.durationFrames}
                      pixelsPerSec={pixelsPerSec}
                      fps={projectFps}
                      isSelected={isSelected('spine', clip.id)}
                      isDragging={dragState?.kind === 'spine-move' && dragState.clipId === clip.id}
                      badges={
                        <>
                          {clip.speed === 0 &&
                            badge('❄ Freeze', 'bg-cyan-950/80 text-cyan-300 border-cyan-800/40')}
                          {clip.speed > 0 &&
                            clip.speed !== 1 &&
                            badge(
                              `${clip.speed}x`,
                              'bg-yellow-950/80 text-yellow-300 border-yellow-800/40',
                            )}
                          {clip.keyer?.enabled &&
                            badge(
                              'Key',
                              'bg-emerald-950/80 text-emerald-300 border-emerald-800/40',
                            )}
                          {clip.muted &&
                            clip.speed !== 0 &&
                            badge('Muted', 'bg-red-950/80 text-red-300 border-red-800/40')}
                        </>
                      }
                      onSelect={() => selectItem({ lane: 'spine', id: clip.id })}
                      onDragStart={(mode, mouseX) => startSpineDrag(clip, mode, mouseX)}
                      onDetachAudio={() => useNLEStore.getState().detachAudio(clip.id)}
                    >
                      {clip.mediaType === 'video' && clip.speed !== 0 && (
                        <ThumbnailStrip
                          sourcePath={clip.proxyPath || clip.sourcePath}
                          width={widthPx}
                          height={LANE_HEIGHTS.spine - 8}
                          inPoint={clip.inPoint}
                          outPoint={clip.outPoint}
                        />
                      )}
                      {clip.fadeIn > 0 && (
                        <div className="absolute left-2 top-0 bottom-0 w-2 bg-gradient-to-r from-green-400/40 to-transparent pointer-events-none" />
                      )}
                      {clip.fadeOut > 0 && (
                        <div className="absolute right-2 top-0 bottom-0 w-2 bg-gradient-to-l from-red-400/40 to-transparent pointer-events-none" />
                      )}
                    </ClipElement>

                    {/* Seam transition badge */}
                    {idx < spine.length - 1 && (
                      <button
                        title={
                          clip.transition
                            ? `Transition: ${clip.transition.type} — click to select clip`
                            : 'Add transition to next clip'
                        }
                        className={`absolute top-1/2 -translate-y-1/2 -translate-x-1/2 z-30 w-[18px] h-[18px] rounded-full flex items-center justify-center border transition-colors cursor-pointer ${
                          clip.transition
                            ? 'bg-[#e5a93c] text-[#151312] border-[#e5a93c] shadow-[0_0_8px_rgba(229,169,60,0.5)]'
                            : 'bg-[#1d1b1a] text-zinc-400 border-white/20 hover:text-[#e5a93c] hover:border-[#e5a93c]/60 opacity-60 hover:opacity-100'
                        }`}
                        style={{
                          left:
                            ((clip.startFrame + clip.durationFrames) / projectFps) * pixelsPerSec,
                        }}
                        onMouseDown={(e) => e.stopPropagation()}
                        onClick={(e) => {
                          e.stopPropagation();
                          selectItem({ lane: 'spine', id: clip.id });
                        }}
                      >
                        {clip.transition ? <Shuffle size={10} /> : <Plus size={11} />}
                      </button>
                    )}
                  </React.Fragment>
                );
              })}
              {spine.length === 0 && (
                <button
                  onClick={() => openFilePicker('spine')}
                  className="absolute left-3 top-1/2 -translate-y-1/2 flex items-center gap-1.5 text-zinc-500 hover:text-[#e5a93c] text-[11px] transition-colors cursor-pointer"
                >
                  <Plus size={13} /> Add your first clip
                </button>
              )}
            </div>

            {/* Audio lane */}
            <div
              className="relative bg-[#191817]"
              style={{ height: LANE_HEIGHTS.audio }}
              onMouseDown={() => selectItem(null)}
            >
              {audio.map((clip) => {
                const widthPx = (clip.durationFrames / projectFps) * pixelsPerSec;
                return (
                  <ClipElement
                    key={clip.id}
                    lane="audio"
                    label={clip.filename ?? basename(clip.sourcePath)}
                    startFrame={clip.startFrame}
                    durationFrames={clip.durationFrames}
                    pixelsPerSec={pixelsPerSec}
                    fps={projectFps}
                    isSelected={isSelected('audio', clip.id)}
                    isDragging={
                      dragState?.kind === 'free' &&
                      dragState.lane === 'audio' &&
                      dragState.id === clip.id
                    }
                    badges={
                      clip.muted
                        ? badge('Muted', 'bg-red-950/80 text-red-300 border-red-800/40')
                        : clip.volume < 1
                          ? badge(
                              `${Math.round(clip.volume * 100)}%`,
                              'bg-emerald-950/80 text-emerald-300 border-emerald-800/40',
                            )
                          : undefined
                    }
                    onSelect={() => selectItem({ lane: 'audio', id: clip.id })}
                    onDragStart={(mode, mouseX) => startFreeDrag('audio', clip.id, mode, mouseX)}
                  >
                    <WaveformBar
                      sourcePath={clip.proxyPath || clip.sourcePath}
                      width={widthPx}
                      height={LANE_HEIGHTS.audio - 8}
                      inPoint={clip.inPoint}
                      outPoint={clip.outPoint}
                    />
                    {clip.muted && (
                      <span className="absolute right-2 top-1/2 -translate-y-1/2 text-red-400/80 pointer-events-none">
                        <VolumeX size={12} />
                      </span>
                    )}
                  </ClipElement>
                );
              })}
              {audio.length === 0 && (
                <span className="absolute left-3 top-1/2 -translate-y-1/2 text-zinc-600 text-[10px] pointer-events-none">
                  Add background music or a voiceover
                </span>
              )}
            </div>

            <TimelinePlayhead pixelsPerSec={pixelsPerSec} />
          </div>
        </div>
      </div>

      <input
        ref={fileInputRef}
        type="file"
        accept="video/*,image/*,audio/*"
        multiple
        className="hidden"
        onChange={(e) => {
          void handleFiles(e.target.files);
          e.target.value = '';
        }}
      />
    </div>
  );
};
