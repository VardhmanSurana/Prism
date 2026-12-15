/**
 * Daily memory + gentle reminders.
 *
 * The backend picks one memory per local date (`/api/v1/memories/today`).
 * Reminders are opt-in and quiet by design:
 * - off by default; "weekly" or "daily" once the user turns them on
 * - daily reminders only for real anniversaries ("3 years ago today"),
 *   never for a random "Remember this?"
 * - only between 09:00 and 20:00 local time
 * - never the same memory twice
 */
import { apiClient } from '@/services/apiClient';
import { isTauriEnvironment } from '@/platform';

export type ReminderFrequency = 'off' | 'weekly' | 'daily';
export type MemoryKind = 'on_this_day' | 'trip_anniversary' | 'rediscover';

export interface MemoryPhoto {
  id: number;
  uuid?: string | null;
  filename: string;
  url: string;
  date_taken?: string | null;
  mime_type?: string | null;
  width: number;
  height: number;
  is_favorite: boolean;
}

export interface DailyMemory {
  key: string;
  kind: MemoryKind;
  title: string;
  subtitle: string;
  years_ago?: number | null;
  event_id?: number | null;
  photo_count: number;
  cover_url?: string | null;
  photos: MemoryPhoto[];
}

export interface ReminderPrefs {
  frequency: ReminderFrequency;
  lastNotifiedAt?: string | null;
  lastNotifiedKey?: string | null;
}

const PREFS_KEY = 'prism_memory_reminders';
const DISMISSED_KEY = 'prism_memory_dismissed';
export const QUIET_BEFORE_HOUR = 9;
export const QUIET_FROM_HOUR = 20;
const WEEK_MS = 7 * 24 * 60 * 60 * 1000;

/** localDate - The user's local calendar date as YYYY-MM-DD. */
export const localDate = (d: Date = new Date()): string => {
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
};

export async function fetchTodayMemory(date: string = localDate()): Promise<DailyMemory | null> {
  const res = await apiClient.get<{ memory: DailyMemory | null }>(
    `/api/v1/memories/today?date=${encodeURIComponent(date)}`
  );
  return res?.memory ?? null;
}

export async function hideMemory(key: string): Promise<void> {
  await apiClient.post('/api/v1/memories/hide', { key });
}

function readJson<T>(key: string, fallback: T): T {
  try {
    const raw = localStorage.getItem(key);
    return raw ? { ...fallback, ...JSON.parse(raw) } : fallback;
  } catch {
    return fallback;
  }
}

export const getReminderPrefs = (): ReminderPrefs =>
  readJson<ReminderPrefs>(PREFS_KEY, { frequency: 'off' });

export function saveReminderPrefs(prefs: ReminderPrefs): void {
  try {
    localStorage.setItem(PREFS_KEY, JSON.stringify(prefs));
  } catch {
    /* storage unavailable: reminders just stay off */
  }
}

/** Card dismissed with "Not today" — hidden until tomorrow. */
export const isDismissedToday = (date: string = localDate()): boolean => {
  try {
    return localStorage.getItem(DISMISSED_KEY) === date;
  } catch {
    return false;
  }
};

export function dismissForToday(date: string = localDate()): void {
  try {
    localStorage.setItem(DISMISSED_KEY, date);
  } catch {
    /* ignore */
  }
}

/** shouldNotify - Pure decision, so it can be tested. */
export function shouldNotify(
  memory: DailyMemory | null,
  prefs: ReminderPrefs,
  now: Date = new Date()
): boolean {
  if (!memory || prefs.frequency === 'off') return false;
  const hour = now.getHours();
  if (hour < QUIET_BEFORE_HOUR || hour >= QUIET_FROM_HOUR) return false;
  if (prefs.lastNotifiedKey === memory.key) return false;

  const last = prefs.lastNotifiedAt ? new Date(prefs.lastNotifiedAt) : null;
  if (prefs.frequency === 'daily') {
    if (memory.kind === 'rediscover') return false;
    return !last || localDate(last) !== localDate(now);
  }
  return !last || now.getTime() - last.getTime() >= WEEK_MS;
}

export function notificationBody(memory: DailyMemory): string {
  const n = memory.photo_count;
  return `${memory.subtitle} · ${n} ${n === 1 ? 'photo' : 'photos'}`;
}

/** requestReminderPermission - Asks once; true when notifications may be shown. */
export async function requestReminderPermission(): Promise<boolean> {
  if (isTauriEnvironment()) {
    try {
      const n = await import('@tauri-apps/plugin-notification');
      if (await n.isPermissionGranted()) return true;
      return (await n.requestPermission()) === 'granted';
    } catch {
      return false;
    }
  }
  if (typeof Notification === 'undefined') return false;
  if (Notification.permission === 'granted') return true;
  if (Notification.permission === 'denied') return false;
  return (await Notification.requestPermission()) === 'granted';
}

async function showNotification(title: string, body: string): Promise<boolean> {
  if (isTauriEnvironment()) {
    try {
      const n = await import('@tauri-apps/plugin-notification');
      if (!(await n.isPermissionGranted())) return false;
      n.sendNotification({ title, body });
      return true;
    } catch {
      return false;
    }
  }
  if (typeof Notification === 'undefined' || Notification.permission !== 'granted') return false;
  const note = new Notification(title, { body, tag: 'prism-memory' });
  note.onclick = () => {
    window.focus();
    note.close();
  };
  return true;
}

export type FrequencyResult = 'saved' | 'blocked';

/** setReminderFrequency - Saves the choice, asking for permission first when turning on. */
export async function setReminderFrequency(value: ReminderFrequency): Promise<FrequencyResult> {
  if (value !== 'off' && !(await requestReminderPermission())) return 'blocked';
  saveReminderPrefs({ ...getReminderPrefs(), frequency: value });
  return 'saved';
}

/**
 * sendTestReminder - Shows today's memory as a notification right away,
 * ignoring quiet hours, so the user can see what reminders look like.
 * Returns false when notifications are blocked.
 */
export async function sendTestReminder(): Promise<boolean> {
  if (!(await requestReminderPermission())) return false;
  let memory: DailyMemory | null = null;
  try {
    memory = await fetchTodayMemory();
  } catch {
    /* fall through to the generic message */
  }
  return memory
    ? showNotification(memory.title, notificationBody(memory))
    : showNotification('Prism memories', "This is how a memory reminder will look.");
}

export async function fetchHiddenCount(): Promise<number> {
  const res = await apiClient.get<{ count: number }>('/api/v1/memories/hidden');
  return res?.count ?? 0;
}

export async function restoreHiddenMemories(): Promise<number> {
  const res = await apiClient.post<{ restored: number }>('/api/v1/memories/restore', {});
  try {
    localStorage.removeItem(DISMISSED_KEY);
  } catch {
    /* ignore */
  }
  return res?.restored ?? 0;
}

/** checkMemoryReminder - Sends today's reminder if one is due. */
export async function checkMemoryReminder(now: Date = new Date()): Promise<boolean> {
  const prefs = getReminderPrefs();
  if (prefs.frequency === 'off') return false;
  let memory: DailyMemory | null = null;
  try {
    memory = await fetchTodayMemory(localDate(now));
  } catch {
    return false;
  }
  if (!memory || !shouldNotify(memory, prefs, now)) return false;
  if (!(await showNotification(memory.title, notificationBody(memory)))) return false;
  saveReminderPrefs({ ...prefs, lastNotifiedAt: now.toISOString(), lastNotifiedKey: memory.key });
  return true;
}

/** startMemoryReminders - Checks a minute after launch, then every 30 minutes. */
export function startMemoryReminders(): () => void {
  const run = () => {
    void checkMemoryReminder();
  };
  const first = window.setTimeout(run, 60_000);
  const every = window.setInterval(run, 30 * 60_000);
  return () => {
    window.clearTimeout(first);
    window.clearInterval(every);
  };
}
