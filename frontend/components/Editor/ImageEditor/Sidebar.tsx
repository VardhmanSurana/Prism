/**
 * Sidebar.tsx
 * Tool selection panel with KokonutUI Smooth Tab animated sliding indicator,
 * strict horizontal scroll prevention, and detached floating hover tooltips.
 */

import React, { useRef, useState } from 'react';
import { motion, AnimatePresence } from 'framer-motion';
import {
  Maximize2,
  Aperture,
  Maximize,
  SlidersHorizontal,
  Sparkles,
  User,
  BookMarked,
  Grid,
  PenTool,
  Scissors,
  Wand2,
} from 'lucide-react';

export type ToolId =
  | 'transform'
  | 'adjust'
  | 'detail'
  | 'portrait'
  | 'background'
  | 'inpaint'
  | 'depth'
  | 'enhance'
  | 'templates'
  | 'frame'
  | 'annotations';

interface SidebarProps {
  activeTool: ToolId | null;
  setActiveTool: (tool: ToolId | null) => void;
  children: React.ReactNode;
}

const DEFAULT_TABS_ORDER: ToolId[] = [
  'templates',
  'adjust',
  'transform',
  'inpaint',
  'background',
  'depth',
  'enhance',
  'portrait',
  'detail',
  'frame',
  'annotations',
];

/**
 * Sidebar - Renders sidebar.
 */
export const Sidebar: React.FC<SidebarProps> = ({ activeTool, setActiveTool, children }) => {
  const sidebarContainerRef = useRef<HTMLDivElement>(null);
  const visibleTabs = DEFAULT_TABS_ORDER;

  const [hoveredTool, setHoveredTool] = useState<{
    id: ToolId;
    top?: number;
    bottom?: number;
    align: 'center' | 'bottom';
  } | null>(null);

  const tabDefinitions: Record<ToolId, { icon: React.ReactNode; label: string; description: string }> = {
    background: { icon: <Scissors size={20} strokeWidth={1.5} />, label: 'Cutout & BG', description: 'AI background removal and custom solid, blur, or image backdrops' },
    inpaint: { icon: <Wand2 size={20} strokeWidth={1.5} />, label: 'Magic Eraser', description: 'Brush over distractions to remove objects with AI' },
    depth: { icon: <Aperture size={20} strokeWidth={1.5} />, label: 'Portrait Blur', description: 'Soft bokeh background blur and focus control' },
    enhance: { icon: <Maximize size={20} strokeWidth={1.5} />, label: 'AI Enhance', description: 'Upscale resolution, restore faces, and reduce noise' },
    templates: { icon: <BookMarked size={20} strokeWidth={1.5} />, label: 'Templates', description: 'Apply one-tap curated photo looks and presets' },
    adjust: { icon: <SlidersHorizontal size={20} strokeWidth={1.5} />, label: 'Adjust', description: 'Auto-enhance, light, and color sliders' },
    detail: { icon: <Sparkles size={20} strokeWidth={1.5} />, label: 'Detail', description: 'Enhance sharpness, clarity, and noise reduction' },
    portrait: { icon: <User size={20} strokeWidth={1.5} />, label: 'Portrait', description: 'Natural skin smoothing and face-centric touch-ups' },
    frame: { icon: <Grid size={20} strokeWidth={1.5} />, label: 'Frames', description: 'Add clean borders and classic photo frames' },
    annotations: { icon: <PenTool size={20} strokeWidth={1.5} />, label: 'Markup', description: 'Draw, highlight, or add text and shapes' },
    transform: { icon: <Maximize2 size={20} strokeWidth={1.5} />, label: 'Crop', description: 'Crop, straighten, rotate, or flip the photo' },
  };

  const shortcutHints: Partial<Record<ToolId, string>> = {
    transform: 'Ctrl+Z/Y undo/redo',
    annotations: 'Ctrl+Z/Y undo/redo, [ ] brush size',
    inpaint: '[ ] brush size',
  };

  const handleMouseEnterButton = (id: ToolId, el: HTMLButtonElement) => {
    const rect = el.getBoundingClientRect();
    const sidebarRect = sidebarContainerRef.current?.getBoundingClientRect();
    if (!sidebarRect) {
      setHoveredTool({ id, top: rect.top + rect.height / 2, align: 'center' });
      return;
    }
    const buttonCenterY = rect.top - sidebarRect.top + rect.height / 2;
    const distFromBottom = sidebarRect.height - buttonCenterY;

    // If button is in the lower region of the sidebar (bottom 150px), anchor to bottom with 28px clearance
    if (distFromBottom < 150) {
      setHoveredTool({
        id,
        bottom: 28,
        align: 'bottom',
      });
    } else {
      const safeTop = Math.max(64, buttonCenterY);
      setHoveredTool({
        id,
        top: safeTop,
        align: 'center',
      });
    }
  };

  return (
    <div
      ref={sidebarContainerRef}
      className="flex h-full shrink-0 relative z-30 bg-[#151312]"
    >
      {/* Narrow vertical tab column on the left - strictly locked to vertical scroll only */}
      <div
        role="tablist"
        aria-label="Image editor tools"
        onScroll={() => setHoveredTool(null)}
        className="w-[56px] shrink-0 bg-[#151312] border-r border-white/10 flex flex-col items-center py-4 space-y-3 h-full overflow-y-auto overflow-x-hidden custom-scrollbar min-h-0 select-none relative"
      >
        {visibleTabs.map(id => {
          const tab = tabDefinitions[id];
          const isActive = activeTool === id;

          return (
            <motion.button
              key={id}
              role="tab"
              aria-selected={isActive}
              aria-controls={isActive ? `tool-panel-${id}` : undefined}
              onClick={() => setActiveTool(id)}
              onMouseEnter={e => handleMouseEnterButton(id, e.currentTarget)}
              onMouseLeave={() => setHoveredTool(null)}
              whileTap={{ scale: 0.93 }}
              className={`group w-[38px] h-[38px] shrink-0 flex flex-col items-center justify-center rounded-xl relative select-none cursor-pointer focus:outline-none transition-colors duration-150 ${
                isActive
                  ? 'text-white font-semibold'
                  : 'text-zinc-400 hover:text-white hover:bg-white/5 border border-transparent'
              }`}
            >
              {/* KokonutUI Smooth Sliding Spring Active Indicator */}
              {isActive && (
                <motion.div
                  layoutId="smoothActiveToolTab"
                  className="absolute inset-0 rounded-xl bg-[#808080]/20 border border-[#D3D3D3] shadow-[0_0_12px_rgba(255,255,255,0.12)] z-0"
                  transition={{
                    type: 'spring',
                    stiffness: 420,
                    damping: 32,
                  }}
                />
              )}

              {/* Violet notification dot for AI Tools */}
              {id === 'inpaint' && !isActive && (
                <div className="absolute right-1 top-1 w-1.5 h-1.5 bg-semantic-ai rounded-full shadow-[0_0_6px_rgba(139,92,246,0.5)] z-10" />
              )}

              {/* Tool Icon */}
              <div
                className={`relative z-10 transition-transform duration-150 ${
                  isActive ? 'scale-105' : 'group-hover:scale-105'
                }`}
              >
                {tab.icon}
              </div>
            </motion.button>
          );
        })}
      </div>

      {/* Detached Floating Hover Tooltip outside the scroll container */}
      <AnimatePresence>
        {hoveredTool && (
          <motion.div
            key={hoveredTool.id}
            initial={{ opacity: 0, x: -6, scale: 0.96 }}
            animate={{ opacity: 1, x: 0, scale: 1 }}
            exit={{ opacity: 0, x: -6, scale: 0.96 }}
            transition={{ duration: 0.12, ease: 'easeOut' }}
            style={
              hoveredTool.align === 'bottom'
                ? { bottom: hoveredTool.bottom }
                : { top: hoveredTool.top }
            }
            className={`absolute left-[62px] ${
              hoveredTool.align === 'bottom' ? '' : '-translate-y-1/2'
            } bg-[#1d1b1a]/95 text-[#f5f0ed] p-3 rounded-xl pointer-events-none shadow-2xl z-[60] border border-white/10 w-52 flex flex-col gap-0.5 text-left backdrop-blur-xl`}
          >
            <span className="text-[11px] font-bold text-white tracking-wide">
              {tabDefinitions[hoveredTool.id]?.label}
            </span>
            <span className="text-[9px] text-zinc-400 font-normal leading-normal whitespace-normal">
              {tabDefinitions[hoveredTool.id]?.description}
            </span>
            {shortcutHints[hoveredTool.id] && (
              <span className="text-[8px] text-[#D3D3D3] font-mono mt-1 font-semibold">
                {shortcutHints[hoveredTool.id]}
              </span>
            )}
          </motion.div>
        )}
      </AnimatePresence>

      {/* Active Panel Content on the right with KokonutUI smooth transitions */}
      {activeTool && (
        <div className="w-[300px] shrink-0 bg-[#1d1b1a] border-r border-white/10 flex flex-col overflow-hidden h-full">
          {/* Header */}
          <div className="px-5 py-3.5 shrink-0 flex items-center border-b border-white/10 bg-[#1d1b1a]">
            <h2 className="text-xs font-bold tracking-wider uppercase text-zinc-200">
              {tabDefinitions[activeTool]?.label}
            </h2>
          </div>

          {/* Animated Panel Body */}
          <div className="flex-1 min-h-0 relative flex flex-col bg-[#1d1b1a] overflow-hidden">
            <AnimatePresence mode="wait" initial={false}>
              <motion.div
                key={activeTool}
                id={`tool-panel-${activeTool}`}
                initial={{ opacity: 0, y: 6, filter: 'blur(3px)' }}
                animate={{ opacity: 1, y: 0, filter: 'blur(0px)' }}
                exit={{ opacity: 0, y: -6, filter: 'blur(3px)' }}
                transition={{
                  duration: 0.2,
                  ease: [0.32, 0.72, 0, 1],
                }}
                className="flex-1 w-full h-full flex flex-col bg-[#1d1b1a] min-h-0 overflow-hidden"
              >
                {children}
              </motion.div>
            </AnimatePresence>
          </div>
        </div>
      )}
    </div>
  );
};
