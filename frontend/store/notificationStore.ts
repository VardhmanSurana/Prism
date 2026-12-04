import { create } from 'zustand';
import { persist } from 'zustand/middleware';

export type NotificationType = 'success' | 'warning' | 'error' | 'info';

export interface NotificationItem {
  id: string;
  type: NotificationType;
  title: string;
  message: string;
  /** Unix epoch milliseconds. */
  timestamp: number;
  read: boolean;
  /** Stable key used to collapse repeated alerts for the same event. */
  dedupeKey?: string;
}

export type LiveStageKey = 'thumbnail' | 'vision' | 'face' | 'ocr' | 'caption';

export interface LiveStage {
  key: LiveStageKey;
  label: string;
  processed: number;
  total: number;
  /** 0-100. */
  progress: number;
  detail?: string;
}

export interface LiveStatus {
  /** Watch-folder import scan is currently running. */
  scanning: boolean;
  paused: boolean;
  pauseReason: string | null;
  pausedStages: string[];
  stages: LiveStage[];
}

export interface AddNotificationInput {
  type: NotificationType;
  title: string;
  message?: string;
  dedupeKey?: string;
  timestamp?: number;
}

export interface NotificationState {
  notifications: NotificationItem[];
  /**
   * Internal dedupe keys that outlive clearAll/clearRead. Without these a
   * reload would replay cleared job failures from the first poll.
   */
  seenEventKeys: string[];
  /** Returns false when the item was rejected as a duplicate/empty entry. */
  add: (input: AddNotificationInput) => boolean;
  markAllRead: () => void;
  markRead: (id: string) => void;
  clearAll: () => void;
  clearRead: () => void;
}

export const MAX_NOTIFICATIONS = 50;
const MAX_SEEN_EVENT_KEYS = 200;

export const EMPTY_LIVE_STATUS: LiveStatus = {
  scanning: false,
  paused: false,
  pauseReason: null,
  pausedStages: [],
  stages: [],
};

const NOTIFICATION_TYPES = new Set<NotificationType>(['success', 'warning', 'error', 'info']);

function makeNotificationId(): string {
  const cryptoApi = typeof globalThis !== 'undefined' ? globalThis.crypto : undefined;
  if (cryptoApi && typeof cryptoApi.randomUUID === 'function') {
    return cryptoApi.randomUUID();
  }
  return `n_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 9)}`;
}

function isNotificationType(value: unknown): value is NotificationType {
  return typeof value === 'string' && NOTIFICATION_TYPES.has(value as NotificationType);
}

/**
 * sanitizeNotifications - Filters arbitrary persisted JSON down to valid
 * entries. localStorage can be edited by hand or left behind by an older
 * schema, so a single corrupt record must not break hydration.
 */
export function sanitizeNotifications(value: unknown): NotificationItem[] {
  if (!Array.isArray(value)) return [];

  const seenIds = new Set<string>();
  const result: NotificationItem[] = [];

  for (const raw of value) {
    if (!raw || typeof raw !== 'object') continue;
    const item = raw as Partial<NotificationItem>;
    if (typeof item.id !== 'string' || item.id.length === 0) continue;
    if (seenIds.has(item.id)) continue;
    if (!isNotificationType(item.type)) continue;
    if (typeof item.title !== 'string') continue;
    if (typeof item.message !== 'string') continue;
    if (typeof item.timestamp !== 'number' || !Number.isFinite(item.timestamp)) continue;

    seenIds.add(item.id);
    result.push({
      id: item.id,
      type: item.type,
      title: item.title,
      message: item.message,
      timestamp: item.timestamp,
      read: Boolean(item.read),
      ...(typeof item.dedupeKey === 'string' && item.dedupeKey
        ? { dedupeKey: item.dedupeKey }
        : {}),
    });
  }

  return result.sort((a, b) => b.timestamp - a.timestamp).slice(0, MAX_NOTIFICATIONS);
}

type PersistedNotificationState = Pick<
  NotificationState,
  'notifications' | 'seenEventKeys'
>;

function sanitizeSeenEventKeys(value: unknown): string[] {
  if (!Array.isArray(value)) return [];
  const unique = new Set<string>();
  for (const entry of value) {
    if (typeof entry === 'string' && entry.length > 0) unique.add(entry);
    if (unique.size >= MAX_SEEN_EVENT_KEYS) break;
  }
  return [...unique].slice(0, MAX_SEEN_EVENT_KEYS);
}

/**
 * mergeNotificationLists - Hydration can finish after the monitor's first
 * poll; keep both sides instead of letting persisted state overwrite a
 * notification that was just added.
 */
function mergeNotificationLists(
  stored: NotificationItem[],
  current: NotificationItem[]
): NotificationItem[] {
  const byId = new Map<string, NotificationItem>();
  const seenDedupeKeys = new Set<string>();

  for (const item of [...stored, ...current]) {
    if (item.dedupeKey) {
      if (seenDedupeKeys.has(item.dedupeKey)) continue;
      seenDedupeKeys.add(item.dedupeKey);
    }
    if (!byId.has(item.id)) byId.set(item.id, item);
  }

  return [...byId.values()]
    .sort((a, b) => b.timestamp - a.timestamp)
    .slice(0, MAX_NOTIFICATIONS);
}

export const useNotificationStore = create<NotificationState>()(
  persist<NotificationState, [], [], PersistedNotificationState>(
    (set, get) => ({
      notifications: [],
      seenEventKeys: [],

      add: (input) => {
        const title = (input.title || '').trim();
        const message = (input.message || '').trim();
        if (!title && !message) return false;

        const dedupeKey = input.dedupeKey?.trim() || undefined;
        const current = get().notifications;
        const seenKeys = get().seenEventKeys;
        if (
          dedupeKey &&
          (seenKeys.includes(dedupeKey) ||
            current.some((item) => item.dedupeKey === dedupeKey))
        ) {
          return false;
        }

        const item: NotificationItem = {
          id: makeNotificationId(),
          type: input.type,
          title: title || 'Notification',
          message,
          timestamp:
            typeof input.timestamp === 'number' && Number.isFinite(input.timestamp)
              ? input.timestamp
              : Date.now(),
          read: false,
          ...(dedupeKey ? { dedupeKey } : {}),
        };

        set({
          notifications: [item, ...current].slice(0, MAX_NOTIFICATIONS),
          seenEventKeys: dedupeKey
            ? [dedupeKey, ...seenKeys].slice(0, MAX_SEEN_EVENT_KEYS)
            : seenKeys,
        });
        return true;
      },

      markAllRead: () =>
        set((state) => {
          if (!state.notifications.some((item) => !item.read)) return state;
          return {
            notifications: state.notifications.map((item) =>
              item.read ? item : { ...item, read: true }
            ),
          };
        }),

      markRead: (id) =>
        set((state) => {
          const index = state.notifications.findIndex((item) => item.id === id && !item.read);
          if (index === -1) return state;
          const next = state.notifications.slice();
          next[index] = { ...next[index], read: true };
          return { notifications: next };
        }),

      clearAll: () =>
        set((state) => (state.notifications.length === 0 ? state : { notifications: [] })),

      clearRead: () =>
        set((state) => {
          const unread = state.notifications.filter((item) => !item.read);
          return unread.length === state.notifications.length
            ? state
            : { notifications: unread };
        }),
    }),
    {
      name: 'prism-notifications',
      version: 1,
      partialize: (state) => ({
        notifications: state.notifications,
        seenEventKeys: state.seenEventKeys,
      }),
      merge: (persisted, current) => {
        const stored = persisted as Partial<PersistedNotificationState> | undefined;
        const seenKeys = [
          ...new Set([
            ...sanitizeSeenEventKeys(current.seenEventKeys),
            ...sanitizeSeenEventKeys(stored?.seenEventKeys),
          ]),
        ].slice(0, MAX_SEEN_EVENT_KEYS);

        return {
          ...current,
          notifications: mergeNotificationLists(
            sanitizeNotifications(stored?.notifications),
            sanitizeNotifications(current.notifications)
          ),
          seenEventKeys: seenKeys,
        };
      },
    }
  )
);

export const selectUnreadCount = (state: NotificationState): number =>
  state.notifications.reduce((count, item) => count + (item.read ? 0 : 1), 0);

/**
 * Live background status is intentionally kept out of the persisted store:
 * it changes on every poll and should not churn localStorage.
 */
interface NotificationLiveState {
  live: LiveStatus;
  setLiveStatus: (live: LiveStatus) => void;
}

function isSameLiveStatus(a: LiveStatus, b: LiveStatus): boolean {
  if (
    a.scanning !== b.scanning ||
    a.paused !== b.paused ||
    a.pauseReason !== b.pauseReason
  ) {
    return false;
  }
  if (
    a.pausedStages.length !== b.pausedStages.length ||
    a.pausedStages.some((stage, index) => stage !== b.pausedStages[index])
  ) {
    return false;
  }
  if (a.stages.length !== b.stages.length) return false;
  return a.stages.every((stage, index) => {
    const next = b.stages[index];
    return (
      stage.key === next.key &&
      stage.label === next.label &&
      stage.processed === next.processed &&
      stage.total === next.total &&
      stage.progress === next.progress &&
      stage.detail === next.detail
    );
  });
}

export const useNotificationLiveStore = create<NotificationLiveState>((set) => ({
  live: EMPTY_LIVE_STATUS,
  setLiveStatus: (live) =>
    set((state) => (isSameLiveStatus(state.live, live) ? state : { live })),
}));
