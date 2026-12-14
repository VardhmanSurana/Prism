/**
 * DraftRecoveryBanner.tsx
 * Sleek, non-intrusive notification banner informing the user that an unsaved edit draft
 * was automatically restored, with direct actions to keep or discard the draft.
 */

import React from 'react';
import { Sparkles, Trash2, Check, X } from 'lucide-react';

interface DraftRecoveryBannerProps {
  timestamp: number | null;
  onDiscard: () => void;
  onKeep: () => void;
}

function formatTimeAgo(timestamp: number | null): string {
  if (!timestamp) return 'earlier';
  const diffMs = Date.now() - timestamp;
  const diffSec = Math.floor(diffMs / 1000);
  const diffMin = Math.floor(diffSec / 60);
  const diffHour = Math.floor(diffMin / 60);
  const diffDay = Math.floor(diffHour / 24);

  if (diffSec < 45) return 'just now';
  if (diffMin < 60) return `${diffMin}m ago`;
  if (diffHour < 24) return `${diffHour}h ago`;
  if (diffDay === 1) return 'yesterday';
  return `${diffDay}d ago`;
}

export const DraftRecoveryBanner: React.FC<DraftRecoveryBannerProps> = ({
  timestamp,
  onDiscard,
  onKeep,
}) => {
  return (
    <aside aria-label="Draft recovery" className="w-full bg-gradient-to-r from-[#2A2A2A]/90 via-[#1E1E1E]/90 to-[#2A2A2A]/90 border-b border-white/15 px-4 py-2 flex items-center justify-between z-30 shadow-md backdrop-blur-md transition-all animate-fadeIn">
      <div className="flex items-center gap-2.5 min-w-0">
        <div className="w-6 h-6 rounded-full bg-white/10 border border-white/20 flex items-center justify-center shrink-0">
          <Sparkles className="w-3.5 h-3.5 text-[#D3D3D3]" />
        </div>
        <div className="text-xs text-[#D3D3D3] truncate">
          <span className="font-medium text-white">Restored unsaved draft</span>
          <span className="text-[#A9A9A9] ml-1.5 font-normal">
            ({formatTimeAgo(timestamp)})
          </span>
        </div>
      </div>

      <div className="flex items-center gap-2 shrink-0">
        <button
          onClick={onDiscard}
          className="flex items-center gap-1.5 px-2.5 py-1 text-xs font-medium text-red-200/90 bg-red-500/15 hover:bg-red-500/25 border border-red-500/30 rounded-lg transition active:scale-95"
          title="Discard draft and reset to original"
        >
          <Trash2 className="w-3 h-3 text-red-400" />
          <span>Discard Draft</span>
        </button>

        <button
          onClick={onKeep}
          className="flex items-center gap-1.5 px-3 py-1 text-xs font-medium text-[#111111] bg-white hover:bg-[#E5E4E2] border border-white rounded-lg transition active:scale-95 shadow-sm"
          title="Keep working on this draft"
        >
          <Check className="w-3 h-3 text-[#111111]" />
          <span>Keep</span>
        </button>

        <button
          onClick={onKeep}
          className="p-1 text-[#A9A9A9] hover:text-white rounded-md hover:bg-white/10 transition"
          aria-label="Dismiss banner"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>
    </aside>
  );
};

