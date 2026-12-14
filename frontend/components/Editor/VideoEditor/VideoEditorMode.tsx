/**
 * VideoEditorMode — Full-screen linear video editor.
 * Layout: top bar, far-left icon rail, left panel, center preview,
 * right inspector, 3-lane timeline at bottom.
 */
import React, { useEffect, useCallback, useState, useRef } from 'react';
import { useNLEStore } from '@/store/nleStore';
import type { Photo } from '@/types';
import { nextAudioId, nextClipId, nextOverlayId } from '@/store/nle/helpers';
import type { NLEProject, VideoClipAnalysis } from '@/types/nle';
import { DEFAULT_EFFECTS, DEFAULT_TRANSFORM } from '@/types/nle';
import { apiClient } from '@/services/apiClient';
import { pollProxyJob } from '@/services/videoProxy';
import { Timeline } from './Timeline/Timeline';
import { InspectorPanel } from './InspectorPanel/InspectorPanel';
import { ExportDialog } from './ExportDialog';
import { LeftSidebar, type EditorPanel } from './LeftSidebar';
import { AssetsPanel } from './AssetsPanel';
import { TextStickersPanel } from './TextStickersPanel';
import { TransitionsPanel } from './TransitionsPanel';
import { LooksPanel } from './LooksPanel';
import { SettingsPanel } from './SettingsPanel';
import { KeyPanel } from '@plugins/corridorkey/KeyPanel';
import { PreviewArea } from './PreviewArea';
import { recoverMissingProxies } from './editorUtils';
import {
  ChevronLeft,
  Undo2,
  Redo2,
  SplitSquareHorizontal,
  Save,
  Download,
  Video,
  Loader2,
} from 'lucide-react';

interface VideoEditorModeProps {
  photo: Photo;
  onClose: () => void;
}

/**
 * VideoEditorMode - Renders video editor mode.
 */
export const VideoEditorMode: React.FC<VideoEditorModeProps> = ({ photo, onClose }) => {
  const projectName = useNLEStore((s) => s.projectName);
  const isDirty = useNLEStore((s) => s.isDirty);
  const isSaving = useNLEStore((s) => s.isSaving);
  const isExportDialogOpen = useNLEStore((s) => s.isExportDialogOpen);

  const canUndo = useNLEStore((s) => s.canUndo());
  const canRedo = useNLEStore((s) => s.canRedo());

  const [isLoading, setIsLoading] = useState(true);
  const [compareMode, setCompareMode] = useState(false);
  const [compareRatio, setCompareRatio] = useState(0.5);
  const [activePanel, setActivePanel] = useState<EditorPanel>('assets');
  const compareDragging = useRef(false);

  // Initialize project on mount / resume existing project for this photo.
  useEffect(() => {
    let cancelled = false;

    // Launched from VideoEditorFromProject: store already loaded, skip init.
    if (!photo.path) {
      setIsLoading(false);
      return;
    }

    async function init() {
      try {
        const analysis = await apiClient.post<VideoClipAnalysis>('/api/v1/nle/clips/analyze', {
          photo_id: Number(photo.id) || photo.id,
          source_path: photo.path,
        });
        if (cancelled) return;

        const { loadProject, createProject } = useNLEStore.getState();
        let project: NLEProject | null = null;
        try {
          const existing = await apiClient.get<NLEProject[] | { projects?: NLEProject[] }>(
            `/api/v1/nle/projects?cover_photo_id=${Number(photo.id)}`,
          );
          const projects = Array.isArray(existing) ? existing : (existing.projects ?? []);
          if (projects.length > 0) {
            project = await apiClient.get<NLEProject>(`/api/v1/nle/projects/${projects[0].id}`);
          }
        } catch {
          project = null;
        }
        if (cancelled) return;

        if (project) {
          loadProject(project);
        } else {
          const projId = await createProject(
            Number(photo.id),
            photo.path,
            photo.filename ?? `Edit ${photo.id}`,
          );
          if (cancelled) return;
          project = await apiClient.get<NLEProject>(`/api/v1/nle/projects/${projId}`);
          if (cancelled || !project) return;
          loadProject(project);
        }

        const state = useNLEStore.getState();
        if (state.spine.length === 0) {
          // Timeline frames always use projectFps, never the source fps.
          const fps = state.projectFps > 0 ? state.projectFps : 30;
          const sourceDuration = analysis.duration > 0 ? analysis.duration : 5;
          const clipId = nextClipId();
          state.addSpineClip({
            id: clipId,
            mediaType: 'video',
            sourceId: analysis.clip_id || photo.id,
            sourcePath: analysis.source_path || photo.path,
            ...(analysis.proxy_path ? { proxyPath: analysis.proxy_path } : {}),
            sourceDuration,
            startFrame: 0,
            durationFrames: Math.max(1, Math.round(sourceDuration * fps)),
            inPoint: 0,
            outPoint: sourceDuration,
            speed: 1,
            fitMode: 'fit',
            volume: 1,
            muted: false,
            fadeIn: 0,
            fadeOut: 0,
            effects: { ...DEFAULT_EFFECTS },
            transform: { ...DEFAULT_TRANSFORM },
          });
          useNLEStore.getState().selectItem({ lane: 'spine', id: clipId });

          if (analysis.job_id && !analysis.proxy_path) {
            pollProxyJob(analysis.job_id, ({ proxyPath, error }) => {
              if (proxyPath) useNLEStore.getState().setClipProxyPath(clipId, proxyPath);
              else if (error) console.warn('[NLE] Proxy encode failed:', error);
            });
          }
        } else {
          // Resumed project: recover proxies for clips saved before their
          // proxy encode finished (or from another session).
          void recoverMissingProxies();
        }
      } catch (e) {
        console.error('Failed to initialize NLE project:', e);
      } finally {
        if (!cancelled) setIsLoading(false);
      }
    }

    void init();
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [photo.id, photo.path]);

  // Auto-save every 30 seconds when dirty.
  useEffect(() => {
    if (!isDirty) return;
    const timer = setInterval(() => {
      void useNLEStore.getState().saveProject();
    }, 30000);
    return () => clearInterval(timer);
  }, [isDirty]);

  const handleSave = useCallback(() => {
    void useNLEStore.getState().saveProject();
  }, []);

  const handleClose = useCallback(() => {
    const state = useNLEStore.getState();
    if (state.isDirty) void state.saveProject();
    onClose();
  }, [onClose]);

  const handleExport = useCallback(() => {
    useNLEStore.getState().setExportDialogOpen(true);
  }, []);

  // Keyboard shortcuts (lane-aware).
  useEffect(() => {
    function handleKeyDown(e: KeyboardEvent) {
      if (e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) return;
      const state = useNLEStore.getState();
      const isCtrl = e.ctrlKey || e.metaKey;
      const playhead = state.playheadPosition;

      if (isCtrl && e.key.toLowerCase() === 'z' && !e.shiftKey) {
        e.preventDefault();
        state.undo();
        return;
      }
      if (
        (isCtrl && e.key.toLowerCase() === 'z' && e.shiftKey) ||
        (isCtrl && e.key.toLowerCase() === 'y')
      ) {
        e.preventDefault();
        state.redo();
        return;
      }
      if (isCtrl && e.key.toLowerCase() === 's') {
        e.preventDefault();
        void state.saveProject();
        return;
      }
      if (isCtrl && e.key.toLowerCase() === 'c') {
        const sel = state.selectedItem;
        if (!sel) return;
        if (sel.lane === 'spine') {
          const clip = state.spine.find((c) => c.id === sel.id);
          if (clip) {
            e.preventDefault();
            state.setClipboardItem({ lane: 'spine', clip: JSON.parse(JSON.stringify(clip)) });
          }
        } else if (sel.lane === 'overlays') {
          const item = state.overlays.find((o) => o.id === sel.id);
          if (item) {
            e.preventDefault();
            state.setClipboardItem({ lane: 'overlays', item: JSON.parse(JSON.stringify(item)) });
          }
        } else {
          const clip = state.audio.find((a) => a.id === sel.id);
          if (clip) {
            e.preventDefault();
            state.setClipboardItem({ lane: 'audio', clip: JSON.parse(JSON.stringify(clip)) });
          }
        }
        return;
      }
      if (isCtrl && e.key.toLowerCase() === 'v') {
        const clip = state.clipboardItem;
        if (!clip) return;
        e.preventDefault();
        const playheadFrame = Math.round(playhead * state.projectFps);
        if (clip.lane === 'spine') {
          const newClip = { ...clip.clip, id: nextClipId(), transition: undefined };
          state.addSpineClip(newClip);
          state.selectItem({ lane: 'spine', id: newClip.id });
        } else if (clip.lane === 'overlays') {
          const newItem = { ...clip.item, id: nextOverlayId(), startFrame: playheadFrame };
          state.addOverlayItem(newItem);
          state.selectItem({ lane: 'overlays', id: newItem.id });
        } else {
          const newClip = { ...clip.clip, id: nextAudioId(), startFrame: playheadFrame };
          state.addAudioClip(newClip);
          state.selectItem({ lane: 'audio', id: newClip.id });
        }
        return;
      }

      switch (e.key) {
        case ' ':
          e.preventDefault();
          if (state.isPlaying) state.pause();
          else state.play();
          break;
        case 'ArrowLeft':
          e.preventDefault();
          state.seek(Math.max(0, playhead - 1 / state.projectFps));
          break;
        case 'ArrowRight':
          e.preventDefault();
          state.seek(playhead + 1 / state.projectFps);
          break;
        case 'Delete':
        case 'Backspace': {
          const sel = state.selectedItem;
          if (!sel) break;
          e.preventDefault();
          if (sel.lane === 'spine') state.removeSpineClip(sel.id);
          else if (sel.lane === 'overlays') state.removeOverlayItem(sel.id);
          else state.removeAudioClip(sel.id);
          break;
        }
        case 's':
        case 'S':
          if (state.selectedItem?.lane === 'spine') {
            e.preventDefault();
            state.splitSpineClip(state.selectedItem.id, playhead);
          }
          break;
        case 'f':
        case 'F':
          if (state.selectedItem?.lane === 'spine') {
            e.preventDefault();
            state.addFreezeFrame(state.selectedItem.id, playhead);
          }
          break;
        case '\\':
          e.preventDefault();
          setCompareMode((prev) => !prev);
          break;
        case 'Escape':
          handleClose();
          break;
      }
    }
    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [handleClose]);

  if (isLoading) {
    return (
      <div className="fixed inset-0 z-[100] bg-[#151312] flex flex-col items-center justify-center gap-6 select-none">
        <div className="relative">
          <div className="w-14 h-14 rounded-2xl bg-[#e5a93c]/15 border border-[#e5a93c]/30 flex items-center justify-center shadow-[0_0_24px_rgba(229,169,60,0.2)]">
            <Video className="w-7 h-7 text-[#e5a93c] animate-pulse" />
          </div>
          <div className="absolute -inset-3 border border-[#e5a93c]/15 rounded-3xl animate-pulse" />
        </div>
        <div className="flex flex-col items-center gap-1.5">
          <p className="text-[#f5f0ed] text-sm font-semibold tracking-wide">
            Initializing Video Editor
          </p>
          <p className="text-zinc-400 text-xs">
            Analyzing audio-visual tracks and setting up timeline...
          </p>
        </div>
        <div className="w-48 h-1 bg-[#1d1b1a] border border-white/10 rounded-full overflow-hidden">
          <div
            className="h-full bg-gradient-to-r from-[#e5a93c]/20 via-[#e5a93c] to-[#e5a93c]/20 animate-[shimmer_1.5s_ease-in-out_infinite]"
            style={{ width: '60%' }}
          />
        </div>
      </div>
    );
  }

  return (
    <div className="fixed inset-0 z-[100] bg-[#151312] text-[#f5f0ed] flex flex-col select-none">
      {/* Top Bar */}
      <div className="h-12 bg-[#151312] border-b border-white/10 flex items-center px-4 gap-4 shrink-0">
        <button
          onClick={handleClose}
          className="text-zinc-400 hover:text-[#f5f0ed] text-xs font-medium flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg hover:bg-white/5 transition-colors cursor-pointer"
        >
          <ChevronLeft size={16} />
          Back
        </button>

        <div className="flex-1 text-center flex items-center justify-center gap-2">
          <input
            type="text"
            value={projectName}
            onChange={(e) => useNLEStore.setState({ projectName: e.target.value, isDirty: true })}
            className="bg-transparent text-[#f5f0ed] text-sm text-center border-b border-transparent hover:border-white/20 focus:border-[#e5a93c] outline-none px-2 py-0.5 transition-colors font-medium tracking-wide"
          />
          <span
            className={`text-[10px] font-mono px-2 py-0.5 rounded-full ${
              isSaving
                ? 'text-amber-400 bg-amber-400/10'
                : isDirty
                  ? 'text-amber-400/80 bg-amber-400/5'
                  : 'text-emerald-400 bg-emerald-400/10'
            }`}
          >
            {isSaving ? 'Saving...' : isDirty ? '● Unsaved' : 'Saved'}
          </span>
        </div>

        <div className="flex items-center gap-1.5">
          <button
            onClick={() => useNLEStore.getState().undo()}
            disabled={!canUndo}
            className="text-zinc-400 hover:text-white disabled:opacity-20 p-2 rounded-lg hover:bg-white/5 transition-all cursor-pointer"
            title="Undo (Ctrl+Z)"
          >
            <Undo2 size={15} />
          </button>
          <button
            onClick={() => useNLEStore.getState().redo()}
            disabled={!canRedo}
            className="text-zinc-400 hover:text-white disabled:opacity-20 p-2 rounded-lg hover:bg-white/5 transition-all cursor-pointer"
            title="Redo (Ctrl+Shift+Z)"
          >
            <Redo2 size={15} />
          </button>

          <div className="h-4 w-px bg-white/10 mx-1" />

          <button
            onClick={() => setCompareMode((prev) => !prev)}
            className={`text-[11px] font-medium flex items-center gap-1.5 border rounded-lg px-2.5 py-1.5 transition-all cursor-pointer ${
              compareMode
                ? 'text-[#e5a93c] border-[#e5a93c]/40 bg-[#e5a93c]/15'
                : 'text-zinc-400 border-white/10 hover:border-white/20 hover:text-white hover:bg-white/5'
            }`}
            title="Toggle Before/After (\\)"
          >
            <SplitSquareHorizontal size={13} />
            Compare
          </button>

          <button
            onClick={handleSave}
            disabled={isSaving || !isDirty}
            className="text-zinc-400 hover:text-white text-[11px] font-medium disabled:opacity-20 px-2.5 py-1.5 rounded-lg hover:bg-white/5 transition-all flex items-center gap-1.5 cursor-pointer"
          >
            {isSaving ? <Loader2 size={13} className="animate-spin" /> : <Save size={13} />}
            Save
          </button>

          <button
            onClick={handleExport}
            className="bg-[#e5a93c] hover:bg-[#d4982f] text-[#151312] text-[11px] font-bold px-3.5 py-1.5 rounded-lg transition-all flex items-center gap-1.5 shadow-md shadow-[#e5a93c]/20 cursor-pointer"
          >
            <Download size={13} strokeWidth={2.5} />
            Export
          </button>
        </div>
      </div>

      {/* Main content: LeftSidebar + panel + Preview + Inspector */}
      <div className="flex-1 flex min-h-0">
        <LeftSidebar activePanel={activePanel} onPanelChange={setActivePanel} />

        {activePanel === 'assets' && <AssetsPanel isOpen={true} coverPhoto={photo} />}
        {activePanel === 'text' && <TextStickersPanel />}
        {activePanel === 'looks' && <LooksPanel />}
        {activePanel === 'transitions' && <TransitionsPanel />}
        {activePanel === 'key' && <KeyPanel />}
        {activePanel === 'settings' && <SettingsPanel />}

        <div className="flex-1 flex items-center justify-center bg-black min-w-0">
          <PreviewArea
            compareMode={compareMode}
            compareRatio={compareRatio}
            setCompareRatio={setCompareRatio}
            compareDragging={compareDragging}
            onSeek={(t) => useNLEStore.getState().seek(t)}
            onPlay={() => useNLEStore.getState().play()}
            onPause={() => useNLEStore.getState().pause()}
          />
        </div>

        <InspectorPanel />
      </div>

      <Timeline />

      {isExportDialogOpen && (
        <ExportDialog onClose={() => useNLEStore.getState().setExportDialogOpen(false)} />
      )}
    </div>
  );
};

export default VideoEditorMode;
