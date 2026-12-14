import { describe, expect, it } from 'vitest';
import { DailyMemory, localDate, notificationBody, shouldNotify } from '../memoryReminders';

const memory = (kind: DailyMemory['kind'], key = 'otd-2023-12-14'): DailyMemory => ({
  key,
  kind,
  title: '3 years ago today',
  subtitle: 'Thursday, 14 December 2023',
  photo_count: 12,
  photos: [],
});

const at = (iso: string) => new Date(iso);

describe('shouldNotify', () => {
  it('stays quiet when off or with nothing to show', () => {
    expect(shouldNotify(memory('on_this_day'), { frequency: 'off' }, at('2026-12-14T11:00:00'))).toBe(false);
    expect(shouldNotify(null, { frequency: 'daily' }, at('2026-12-14T11:00:00'))).toBe(false);
  });

  it('respects quiet hours', () => {
    const m = memory('on_this_day');
    expect(shouldNotify(m, { frequency: 'daily' }, at('2026-12-14T08:59:00'))).toBe(false);
    expect(shouldNotify(m, { frequency: 'daily' }, at('2026-12-14T09:00:00'))).toBe(true);
    expect(shouldNotify(m, { frequency: 'daily' }, at('2026-12-14T20:00:00'))).toBe(false);
  });

  it('daily: anniversaries only, once a day, never the same memory twice', () => {
    const now = at('2026-12-14T11:00:00');
    expect(shouldNotify(memory('rediscover'), { frequency: 'daily' }, now)).toBe(false);
    expect(shouldNotify(memory('trip_anniversary', 'event-3'), { frequency: 'daily' }, now)).toBe(true);
    const sentToday = { frequency: 'daily' as const, lastNotifiedAt: at('2026-12-14T09:30:00').toISOString(), lastNotifiedKey: 'event-3' };
    expect(shouldNotify(memory('on_this_day'), sentToday, now)).toBe(false);
    const sentYesterday = { ...sentToday, lastNotifiedAt: at('2026-12-13T10:00:00').toISOString() };
    expect(shouldNotify(memory('on_this_day'), sentYesterday, now)).toBe(true);
    expect(shouldNotify(memory('trip_anniversary', 'event-3'), sentYesterday, now)).toBe(false);
  });

  it('weekly: at most one a week, any kind', () => {
    const prefs = { frequency: 'weekly' as const, lastNotifiedAt: at('2026-12-09T10:00:00').toISOString(), lastNotifiedKey: 'event-1' };
    expect(shouldNotify(memory('rediscover', 'event-2'), prefs, at('2026-12-14T11:00:00'))).toBe(false);
    expect(shouldNotify(memory('rediscover', 'event-2'), prefs, at('2026-12-16T11:00:00'))).toBe(true);
  });
});

describe('helpers', () => {
  it('formats the local date and the notification body', () => {
    expect(localDate(new Date(2026, 0, 5, 23, 30))).toBe('2026-01-05');
    expect(notificationBody(memory('on_this_day'))).toBe('Thursday, 14 December 2023 · 12 photos');
  });
});
