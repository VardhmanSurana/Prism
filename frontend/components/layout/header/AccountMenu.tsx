import React, { useState, useRef, useEffect } from 'react';
import { User, Shield, KeyRound, LogOut, Settings, ChevronDown, Laptop } from 'lucide-react';
import { useAuthStore } from '@/store/authStore';
import type { ViewMode } from '@/types';

interface AccountMenuProps {
  onChangeView?: (view: ViewMode) => void;
  compact?: boolean;
}

/**
 * AccountMenu - Header affordance displaying current sign-in status,
 * role/principal identity, quick navigation to Security settings, and sign-out.
 */
export const AccountMenu: React.FC<AccountMenuProps> = ({ onChangeView, compact = false }) => {
  const [isOpen, setIsOpen] = useState(false);
  const menuRef = useRef<HTMLDivElement>(null);

  const account = useAuthStore((s) => s.account);
  const isLoopback = useAuthStore((s) => s.isLoopback);
  const logout = useAuthStore((s) => s.logout);

  useEffect(() => {
    const handleClickOutside = (event: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(event.target as Node)) {
        setIsOpen(false);
      }
    };
    document.addEventListener('mousedown', handleClickOutside);
    return () => document.removeEventListener('mousedown', handleClickOutside);
  }, []);

  const handleOpenSecurity = () => {
    setIsOpen(false);
    if (onChangeView) {
      onChangeView('settings');
    }
    window.dispatchEvent(new CustomEvent('prism:open-settings', { detail: { tab: 'security' } }));
  };

  const handleSignOut = async () => {
    setIsOpen(false);
    await logout();
  };

  const kind = account?.kind || (isLoopback ? 'loopback' : 'unknown');
  const isSession = kind === 'session';
  const isApiKey = kind === 'api_key';
  const isLocal = kind === 'loopback';

  const displayName = account?.username || (isLocal ? 'This Machine' : isApiKey ? 'API Key' : 'Signed In');
  const role = account?.role || (isLocal ? 'admin' : 'user');

  return (
    <div className="relative" ref={menuRef}>
      <button
        type="button"
        onClick={() => setIsOpen(!isOpen)}
        aria-haspopup="true"
        aria-expanded={isOpen}
        title={isLocal ? 'Connected locally (machine trust)' : `Signed in as ${displayName}`}
        className={`h-9 rounded-full border transition-all flex items-center gap-2 cursor-pointer active:scale-95 ${
          compact ? 'p-2' : 'px-2.5 sm:px-3'
        } ${
          isOpen
            ? 'bg-[#242120] border-[#e5a93c]/50 text-[#f5f5f4]'
            : 'bg-[#181514] border-[#292524] hover:bg-[#23201e] hover:border-[#3a3533] text-[#a8a29e] hover:text-[#f5f5f4]'
        }`}
      >
        <div className="w-5 h-5 rounded-full bg-[#292524] flex items-center justify-center shrink-0 border border-white/5">
          {isLocal ? (
            <Laptop size={12} className="text-[#38bdf8]" />
          ) : isApiKey ? (
            <KeyRound size={12} className="text-[#a78bfa]" />
          ) : (
            <User size={12} className="text-[#e5a93c]" />
          )}
        </div>

        {!compact && (
          <span className="text-xs font-medium max-w-[100px] truncate hidden md:inline text-[#f5f5f4]">
            {displayName}
          </span>
        )}

        <ChevronDown
          size={12}
          className={`text-[#78716c] transition-transform duration-200 ${isOpen ? 'rotate-180' : ''}`}
        />
      </button>

      {isOpen && (
        <div className="absolute right-0 top-full mt-2 w-64 py-2 bg-[#181514] border border-[#292524] rounded-2xl shadow-[0_16px_40px_rgba(0,0,0,0.7)] backdrop-blur-xl z-50 animate-in fade-in zoom-in-95 duration-150 select-none">
          {/* Identity header */}
          <div className="px-4 py-2.5 border-b border-[#292524]">
            <div className="flex items-center justify-between gap-2">
              <span className="text-xs font-semibold text-[#f5f5f4] truncate">{displayName}</span>
              <span className="text-[10px] font-mono uppercase tracking-wider px-1.5 py-0.5 rounded bg-[#292524] text-[#a8a29e] border border-white/5 shrink-0">
                {role}
              </span>
            </div>
            <div className="text-[11px] text-[#78716c] mt-0.5 flex items-center gap-1.5">
              <span
                className={`w-1.5 h-1.5 rounded-full ${
                  isLocal ? 'bg-sky-400' : isApiKey ? 'bg-purple-400' : 'bg-emerald-400'
                }`}
              />
              <span>
                {isLocal
                  ? 'Local socket (machine owner)'
                  : isApiKey
                    ? 'Authenticated via API Key'
                    : 'Active remote session'}
              </span>
            </div>
          </div>

          {/* Navigation to Security & Access */}
          <div className="py-1">
            <button
              type="button"
              onClick={handleOpenSecurity}
              className="w-full flex items-center gap-3 px-4 py-2 text-xs text-[#d6d3d1] hover:bg-[#23201e] hover:text-[#f5f5f4] transition-colors text-left cursor-pointer"
            >
              <Shield size={14} className="text-[#e5a93c]" />
              <div>
                <div className="font-medium">Account & Security</div>
                <div className="text-[10px] text-[#78716c]">Manage sessions, password & keys</div>
              </div>
            </button>
          </div>

          {/* Sign out affordance (when authenticated via session) */}
          {isSession && (
            <div className="pt-1 mt-1 border-t border-[#292524]">
              <button
                type="button"
                onClick={() => void handleSignOut()}
                className="w-full flex items-center gap-3 px-4 py-2 text-xs text-rose-400 hover:bg-rose-500/10 hover:text-rose-300 transition-colors text-left cursor-pointer"
              >
                <LogOut size={14} />
                <div className="font-medium">Sign out of this device</div>
              </button>
            </div>
          )}
        </div>
      )}
    </div>
  );
};
