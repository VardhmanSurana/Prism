import React, { useEffect, useRef, useState } from 'react';
import {
  Activity,
  AlertTriangle,
  Bell,
  BellOff,
  CheckCheck,
  CheckCircle2,
  Info,
  PauseCircle,
  Trash2,
  XCircle,
} from 'lucide-react';
import { AnimatePresence, motion } from 'framer-motion';
import { startNotificationMonitor } from '@/services/notificationService';
import {
  selectUnreadCount,
  useNotificationLiveStore,
  useNotificationStore,
  type LiveStageKey,
  type NotificationType,
} from '@/store/notificationStore';

const STAGE_BAR_COLORS: Record<LiveStageKey, string> = {
  thumbnail: 'bg-[#e5a93c]',
  vision: 'bg-indigo-400',
  face: 'bg-pink-400',
  ocr: 'bg-teal-400',
  caption: 'bg-violet-400',
};

const NOTIFICATION_STYLES: Record<
  NotificationType,
  { container: string; icon: string }
> = {
  success: {
    container: 'border-emerald-500/25 bg-emerald-500/10',
    icon: 'text-emerald-400',
  },
  warning: {
    container: 'border-amber-500/25 bg-amber-500/10',
    icon: 'text-amber-400',
  },
  error: {
    container: 'border-red-500/25 bg-red-500/10',
    icon: 'text-red-400',
  },
  info: {
    container: 'border-sky-500/25 bg-sky-500/10',
    icon: 'text-sky-400',
  },
};

const PAUSED_STAGE_LABELS: Record<string, string> = {
  siglip: 'Vision indexing',
  embedding: 'Vision indexing',
  embeddings: 'Vision indexing',
  face: 'Face detection',
  faces: 'Face detection',
  face_detection: 'Face detection',
  face_id: 'Face detection',
  ocr: 'Text extraction',
  ocr_bbox: 'Text extraction',
  rapid_ocr: 'Text extraction',
  vision: 'AI captioning',
  gemma: 'AI captioning',
  summary: 'AI captioning',
  florence2: 'AI captioning',
  caption: 'AI captioning',
  captions: 'AI captioning',
  thumbnail: 'Thumbnails',
  thumbnails: 'Thumbnails',
  thumbnail_backfill: 'Thumbnails',
};

function pausedStageLabel(stage: string): string {
  return PAUSED_STAGE_LABELS[stage] ?? stage.replace(/_/g, ' ');
}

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

function NotificationTypeIcon({ type }: { type: NotificationType }) {
  const className = `h-3 w-3 ${NOTIFICATION_STYLES[type].icon}`;
  switch (type) {
    case 'success':
      return <CheckCircle2 className={className} aria-hidden="true" />;
    case 'warning':
      return <AlertTriangle className={className} aria-hidden="true" />;
    case 'error':
      return <XCircle className={className} aria-hidden="true" />;
    case 'info':
    default:
      return <Info className={className} aria-hidden="true" />;
  }
}

/**
 * NotificationsButton - Durable notification history plus a truthful snapshot
 * of currently running background stages.
 */
export const NotificationsButton: React.FC = () => {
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
  const isLive = live.scanning || live.paused || live.stages.length > 0;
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
              <div className="mb-2 flex items-center gap-1.5">
                <Activity
                  size={12}
                  className={isLive ? 'text-emerald-400' : 'text-[#78716c]'}
                  aria-hidden="true"
                />
                <span className="text-[10px] font-bold uppercase tracking-[0.18em] text-[#a8a29e]">
                  Live
                </span>
                {isLive && (
                  <span className="ml-auto text-[9px] font-medium text-[#78716c]">
                    updated every 12s
                  </span>
                )}
              </div>

              {live.paused && (
                <div className="mb-2 flex items-start gap-2 rounded-lg border border-amber-500/20 bg-amber-500/5 px-2.5 py-2">
                  <PauseCircle
                    size={12}
                    className="mt-0.5 shrink-0 text-amber-400"
                    aria-hidden="true"
                  />
                  <div className="min-w-0 text-[10px] leading-relaxed text-[#a8a29e]">
                    <span className="font-semibold text-amber-300">Paused</span>
                    {live.pauseReason && <span> · {live.pauseReason}</span>}
                    {live.pausedStages.length > 0 && (
                      <div className="mt-0.5 text-[#78716c]">
                        {live.pausedStages.map(pausedStageLabel).join(', ')}
                      </div>
                    )}
                  </div>
                </div>
              )}

              <div className="space-y-2.5">
                {live.scanning && (
                  <div className="space-y-1">
                    <div className="flex items-center justify-between gap-2 text-[10px]">
                      <span className="font-medium text-[#d6d3d1]">
                        Importing &amp; Syncing Library
                      </span>
                      <span className="text-[#78716c]">Scanning…</span>
                    </div>
                    <div
                      className="h-1 overflow-hidden rounded-full bg-[#292524]"
                      role="progressbar"
                      aria-label="Watched folder scan in progress"
                      aria-valuetext="Scanning watched folders"
                    >
                      <div className="h-full w-1/3 animate-pulse rounded-full bg-emerald-400" />
                    </div>
                  </div>
                )}

                {live.stages.map((stage) => (
                  <div key={stage.key} className="space-y-1">
                    <div className="flex items-center justify-between gap-2 text-[10px]">
                      <span className="truncate font-medium text-[#d6d3d1]">
                        {stage.label}
                      </span>
                      <span className="shrink-0 font-mono text-[9px] text-[#78716c]">
                        {stage.processed.toLocaleString()} / {stage.total.toLocaleString()}
                        {stage.detail ? ` · ${stage.detail}` : ''}
                      </span>
                    </div>
                    <div
                      className="h-1 overflow-hidden rounded-full bg-[#292524]"
                      role="progressbar"
                      aria-label={`${stage.label} progress`}
                      aria-valuemin={0}
                      aria-valuemax={100}
                      aria-valuenow={Math.round(stage.progress)}
                      aria-valuetext={`${stage.processed} of ${stage.total}${
                        stage.detail ? `, ${stage.detail}` : ''
                      }`}
                    >
                      <div
                        className={`h-full rounded-full transition-[width] duration-500 ease-out ${
                          STAGE_BAR_COLORS[stage.key]
                        }`}
                        style={{ width: `${Math.max(2, stage.progress)}%` }}
                      />
                    </div>
                  </div>
                ))}

                {!live.scanning && live.stages.length === 0 && !live.paused && (
                  <p className="text-[11px] text-[#78716c]">
                    Nothing is running right now.
                  </p>
                )}
              </div>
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
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
};
