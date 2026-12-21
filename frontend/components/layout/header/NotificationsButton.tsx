import React, { useEffect, useRef, useState } from 'react';
import {
  ArrowRight,
  Bell,
  BellOff,
  CheckCheck,
  Trash2,
} from 'lucide-react';
import { AnimatePresence, motion } from 'framer-motion';
import { startNotificationMonitor } from '@/services/notificationService';
import {
  selectUnreadCount,
  useNotificationLiveStore,
  useNotificationStore,
} from '@/store/notificationStore';
import {
  AttentionSummary,
  NOTIFICATION_STYLES,
  NotificationTypeIcon,
  liveStatusIsActive,
} from './AttentionSummary';

function timeAgo(timestamp: number, now: number): string {
  const elapsed = Math.max(0, now - timestamp);
  const minute = 60_000;

  if (elapsed < minute) return 'just now';
  const minutes = Math.floor(elapsed / minute);
  if (minutes < 60) return `${minutes}m ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours}h ago`;
  const days = Math.floor(hours / 24);
  if (days < 7) return `${days}d ago`;

  return new Date(timestamp).toLocaleDateString(undefined, {
    month: 'short',
    day: 'numeric',
  });
}

interface NotificationsButtonProps {
  /** Opens the full Activity Center (jobs, history, diagnostics). */
  onOpenActivityCenter?: (tab?: 'jobs' | 'diagnostics' | 'health' | 'storage') => void;
}

/**
 * NotificationsButton - Durable notification history plus a truthful snapshot
 * of currently running background stages.
 */
export const NotificationsButton: React.FC<NotificationsButtonProps> = ({
  onOpenActivityCenter,
}) => {
  const [isOpen, setIsOpen] = useState(false);
  const [now, setNow] = useState(() => Date.now());

  const notifications = useNotificationStore((state) => state.notifications);
  const unreadCount = useNotificationStore(selectUnreadCount);
  const markAllRead = useNotificationStore((state) => state.markAllRead);
  const markRead = useNotificationStore((state) => state.markRead);
  const clearAll = useNotificationStore((state) => state.clearAll);
  const clearRead = useNotificationStore((state) => state.clearRead);
  const live = useNotificationLiveStore((state) => state.live);

  const containerRef = useRef<HTMLDivElement>(null);
  const buttonRef = useRef<HTMLButtonElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);

  // Polling is the source of truth; SSE only nudges an early refresh.
  useEffect(() => startNotificationMonitor(), []);

  useEffect(() => {
    if (!isOpen) return;
    const timer = window.setInterval(() => setNow(Date.now()), 60_000);
    return () => window.clearInterval(timer);
  }, [isOpen]);

  useEffect(() => {
    if (!isOpen) return;
    const frame = window.requestAnimationFrame(() => panelRef.current?.focus());
    return () => window.cancelAnimationFrame(frame);
  }, [isOpen]);

  useEffect(() => {
    if (!isOpen) return;

    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return;
      event.stopPropagation();
      setIsOpen(false);
      buttonRef.current?.focus();
    };

    document.addEventListener('keydown', handleKeyDown);
    return () => document.removeEventListener('keydown', handleKeyDown);
  }, [isOpen]);

  useEffect(() => {
    const handleClickOutside = (event: MouseEvent) => {
      if (containerRef.current && !containerRef.current.contains(event.target as Node)) {
        setIsOpen(false);
      }
    };
    document.addEventListener('mousedown', handleClickOutside, { passive: true });
    return () => document.removeEventListener('mousedown', handleClickOutside);
  }, []);

  const readCount = notifications.length - unreadCount;
  const isLive = liveStatusIsActive(live);
  const hasUnread = unreadCount > 0;
  const badgeLabel = unreadCount > 99 ? '99+' : String(unreadCount);

  const toggleOpen = () => {
    if (!isOpen) setNow(Date.now());
    setIsOpen(!isOpen);
  };

  return (
    <div className="relative" ref={containerRef}>
      <button
        ref={buttonRef}
        type="button"
        onClick={toggleOpen}
        aria-label={hasUnread ? `Notifications, ${unreadCount} unread` : 'Notifications'}
        aria-expanded={isOpen}
        aria-controls="notifications-panel"
        aria-haspopup="dialog"
        className={`relative flex h-9 w-9 items-center justify-center rounded-full border transition-all active:scale-95 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#e5a93c]/60 ${
          isOpen
            ? 'border-[#3a3533] bg-[#292524] text-[#f5f5f4]'
            : 'border-[#292524] bg-[#181514] text-[#a8a29e] hover:border-[#3a3533] hover:bg-[#23201e] hover:text-[#f5f5f4]'
        }`}
      >
        <Bell size={16} className={hasUnread ? 'text-[#e5a93c]' : undefined} />
        {hasUnread ? (
          <span
            className="absolute -right-0.5 -top-0.5 flex h-4 min-w-[16px] items-center justify-center rounded-full bg-[#e5a93c] px-1 text-[9px] font-bold leading-none text-[#151312] ring-2 ring-[#0c0a09]"
            aria-hidden="true"
          >
            {badgeLabel}
          </span>
        ) : isLive ? (
          <span
            className="absolute right-1 top-1 h-1.5 w-1.5 animate-pulse rounded-full bg-[#e5a93c]"
            aria-hidden="true"
          />
        ) : null}
      </button>

      <AnimatePresence>
        {isOpen && (
          <motion.div
            ref={panelRef}
            id="notifications-panel"
            role="dialog"
            aria-label="Notifications"
            tabIndex={-1}
            initial={{ opacity: 0, y: -6, scale: 0.98 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, y: -6, scale: 0.98 }}
            transition={{ duration: 0.15, ease: 'easeOut' }}
            className="absolute right-0 top-full z-50 mt-2 w-[380px] max-w-[calc(100vw-2rem)] overflow-hidden rounded-2xl border border-[#292524] bg-[#12100f] shadow-[0_24px_64px_rgba(0,0,0,0.7)] outline-none"
          >
            <div className="flex items-center justify-between gap-2 border-b border-[#292524] px-4 py-3">
              <div className="flex min-w-0 items-center gap-2">
                <h2 className="truncate text-xs font-semibold text-[#f5f5f4]">
                  Notifications
                </h2>
                {hasUnread && (
                  <span className="shrink-0 rounded-full bg-[#e5a93c]/15 px-1.5 py-0.5 text-[9px] font-semibold text-[#e5a93c]">
                    {unreadCount} new
                  </span>
                )}
              </div>

              <div className="flex shrink-0 items-center gap-1">
                <button
                  type="button"
                  onClick={markAllRead}
                  disabled={!hasUnread}
                  title="Mark all notifications as read"
                  className="flex items-center gap-1 rounded-md px-1.5 py-1 text-[10px] font-medium text-[#a8a29e] transition-colors hover:bg-[#23201e] hover:text-[#f5f5f4] disabled:cursor-default disabled:opacity-40 focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-[#e5a93c]/60"
                >
                  <CheckCheck size={12} aria-hidden="true" />
                  <span>Mark all read</span>
                </button>
                <button
                  type="button"
                  onClick={clearAll}
                  disabled={notifications.length === 0}
                  title="Clear all notifications"
                  className="flex items-center gap-1 rounded-md px-1.5 py-1 text-[10px] font-medium text-[#a8a29e] transition-colors hover:bg-[#23201e] hover:text-[#f5f5f4] disabled:cursor-default disabled:opacity-40 focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-[#e5a93c]/60"
                >
                  <Trash2 size={12} aria-hidden="true" />
                  <span>Clear</span>
                </button>
              </div>
            </div>

            <div className="border-b border-[#292524] bg-[#0f0d0c] px-4 py-3">
              {isLive && (
                <span className="mb-2 block text-right text-[9px] font-medium text-[#78716c]">
                  updated every 12s
                </span>
              )}
              <AttentionSummary live={live} />
            </div>

            <div className="max-h-[300px] overflow-y-auto custom-scrollbar">
              {notifications.length === 0 ? (
                <div className="flex flex-col items-center justify-center px-6 py-8 text-center">
                  <div className="mb-2.5 flex h-9 w-9 items-center justify-center rounded-full border border-[#292524] bg-[#181514]">
                    <BellOff size={15} className="text-[#78716c]" aria-hidden="true" />
                  </div>
                  <p className="text-xs font-medium text-[#d6d3d1]">
                    No notifications yet
                  </p>
                  <p className="mt-1 max-w-[240px] text-[10px] leading-relaxed text-[#78716c]">
                    Background jobs, imports, and library health alerts will appear here.
                  </p>
                </div>
              ) : (
                <ul aria-label="Notification history">
                  {notifications.map((item) => {
                    const styles = NOTIFICATION_STYLES[item.type];
                    return (
                      <li key={item.id} className="border-b border-[#292524]/60 last:border-b-0">
                        <button
                          type="button"
                          onClick={() => {
                            if (!item.read) markRead(item.id);
                          }}
                          aria-label={`${item.read ? '' : 'Unread. '}${item.title}. ${
                            item.message
                          } ${timeAgo(item.timestamp, now)}`}
                          className={`flex w-full items-start gap-3 px-4 py-3 text-left transition-colors hover:bg-[#1c1917] focus-visible:bg-[#1c1917] focus-visible:outline-none ${
                            item.read ? 'opacity-70' : ''
                          }`}
                        >
                          <span
                            className={`mt-0.5 flex h-6 w-6 shrink-0 items-center justify-center rounded-full border ${styles.container}`}
                          >
                            <NotificationTypeIcon type={item.type} />
                          </span>

                          <span className="min-w-0 flex-1">
                            <span className="flex items-start justify-between gap-2">
                              <span
                                className={`text-[11px] leading-snug ${
                                  item.read
                                    ? 'font-medium text-[#d6d3d1]'
                                    : 'font-semibold text-[#f5f5f4]'
                                }`}
                              >
                                {item.title}
                              </span>
                              <time
                                dateTime={new Date(item.timestamp).toISOString()}
                                className="shrink-0 pt-0.5 text-[9px] text-[#78716c]"
                              >
                                {timeAgo(item.timestamp, now)}
                              </time>
                            </span>
                            {item.message && (
                              <span className="mt-0.5 line-clamp-2 text-[10px] leading-relaxed text-[#a8a29e]">
                                {item.message}
                              </span>
                            )}
                          </span>

                          {!item.read && (
                            <span
                              className="mt-1.5 h-1.5 w-1.5 shrink-0 rounded-full bg-[#e5a93c]"
                              aria-hidden="true"
                            />
                          )}
                        </button>
                      </li>
                    );
                  })}
                </ul>
              )}
            </div>

            {notifications.length > 0 && (
              <div className="flex items-center justify-between border-t border-[#292524] px-4 py-2">
                <span className="text-[10px] text-[#78716c]">
                  {hasUnread ? `${unreadCount} unread` : 'All caught up'}
                </span>
                <button
                  type="button"
                  onClick={clearRead}
                  disabled={readCount === 0}
                  className="rounded-md px-1.5 py-1 text-[10px] font-medium text-[#a8a29e] transition-colors hover:bg-[#23201e] hover:text-[#f5f5f4] disabled:cursor-default disabled:opacity-40 focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-[#e5a93c]/60"
                >
                  Clear read
                </button>
              </div>
            )}

            {onOpenActivityCenter && (
              <button
                type="button"
                onClick={() => {
                  setIsOpen(false);
                  onOpenActivityCenter('jobs');
                }}
                className="flex w-full items-center justify-between border-t border-[#292524] px-4 py-2.5 text-left text-[10px] font-semibold text-[#a8a29e] transition-colors hover:bg-[#1c1917] hover:text-[#f5f5f4] focus-visible:bg-[#1c1917] focus-visible:outline-none"
              >
                <span>Open Activity Center</span>
                <ArrowRight size={12} aria-hidden="true" />
              </button>
            )}
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
};
