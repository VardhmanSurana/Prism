import React, { useEffect, useRef, useState } from 'react';
import { Bell, BellOff, CalendarHeart, EyeOff, Plane, Sparkles, X } from 'lucide-react';
import { photoSrc } from '@/constants';
import {
  DailyMemory,
  ReminderFrequency,
  dismissForToday,
  fetchTodayMemory,
  getReminderPrefs,
  hideMemory,
  isDismissedToday,
  localDate,
  requestReminderPermission,
  saveReminderPrefs,
} from '@/services/memoryReminders';

export interface DailyMemoryCardProps {
  onOpen: (memory: DailyMemory) => void;
}

const EYEBROW: Record<DailyMemory['kind'], string> = {
  on_this_day: 'On this day',
  trip_anniversary: 'Anniversary',
  rediscover: 'From your library',
};

const FREQUENCIES: { value: ReminderFrequency; label: string; hint: string }[] = [
  { value: 'off', label: 'Off', hint: 'No reminders' },
  { value: 'weekly', label: 'Weekly', hint: 'At most one a week' },
  { value: 'daily', label: 'Daily', hint: 'Only on real anniversaries' },
];

/**
 * DailyMemoryCard - One memory a day at the top of the gallery, with gentle,
 * opt-in reminders.
 */
export const DailyMemoryCard: React.FC<DailyMemoryCardProps> = ({ onOpen }) => {
  const today = localDate();
  const [memory, setMemory] = useState<DailyMemory | null>(null);
  const [gone, setGone] = useState(() => isDismissedToday(today));
  const [frequency, setFrequency] = useState<ReminderFrequency>(() => getReminderPrefs().frequency);
  const [menuOpen, setMenuOpen] = useState(false);
  const [blocked, setBlocked] = useState(false);
  const menuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (gone) return;
    let alive = true;
    fetchTodayMemory(today)
      .then((m) => alive && setMemory(m))
      .catch(() => alive && setMemory(null));
    return () => {
      alive = false;
    };
  }, [today, gone]);

  useEffect(() => {
    if (!menuOpen) return;
    const close = (e: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) setMenuOpen(false);
    };
    window.addEventListener('mousedown', close);
    return () => window.removeEventListener('mousedown', close);
  }, [menuOpen]);

  if (gone || !memory) return null;

  const chooseFrequency = async (value: ReminderFrequency) => {
    setBlocked(false);
    if (value !== 'off' && !(await requestReminderPermission())) {
      setBlocked(true);
      return;
    }
    saveReminderPrefs({ ...getReminderPrefs(), frequency: value });
    setFrequency(value);
    setMenuOpen(false);
  };

  const notToday = () => {
    dismissForToday(today);
    setGone(true);
  };

  const neverAgain = async () => {
    try {
      await hideMemory(memory.key);
    } finally {
      // Tomorrow brings a different memory either way.
      dismissForToday(today);
      setGone(true);
    }
  };

  const Icon = memory.kind === 'trip_anniversary' ? Plane : memory.kind === 'on_this_day' ? CalendarHeart : Sparkles;
  const n = memory.photo_count;

  return (
    <section
      aria-label="Today's memory"
      className="relative my-4 rounded-2xl border border-[#292524] bg-[#1c1917] shadow-[0_8px_32px_rgba(0,0,0,0.45)]"
    >
      <div className="flex flex-col sm:flex-row gap-4 sm:gap-6 p-4 sm:p-5">
        <button
          type="button"
          onClick={() => onOpen(memory)}
          className="relative w-full sm:w-56 h-40 sm:h-36 shrink-0 rounded-xl overflow-hidden bg-[#292524] cursor-pointer group"
          aria-label={`Open ${memory.title}`}
        >
          {memory.cover_url && (
            <img
              src={photoSrc({ url: memory.cover_url }, 640)}
              alt=""
              className="w-full h-full object-cover group-hover:scale-105 transition-transform duration-700"
            />
          )}
        </button>

        <div className="flex-1 min-w-0 flex flex-col justify-between gap-3">
          <div className="space-y-1.5">
            <span className="inline-flex items-center gap-1.5 text-[11px] uppercase tracking-wider text-[#a8a29e]">
              <Icon size={13} />
              {EYEBROW[memory.kind]}
            </span>
            <h3 className="font-serif text-2xl text-[#f5f5f4] leading-snug">{memory.title}</h3>
            <p className="text-sm text-[#a8a29e] truncate">
              {memory.subtitle} · {n} {n === 1 ? 'photo' : 'photos'}
            </p>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={() => onOpen(memory)}
              className="px-4 py-2 rounded-full bg-[#f5f5f4] text-[#151312] text-xs font-semibold hover:bg-white active:scale-95 transition-all cursor-pointer flex items-center gap-1.5"
            >
              <Sparkles size={14} />
              Relive
            </button>

            <div className="relative" ref={menuRef}>
              <button
                type="button"
                onClick={() => setMenuOpen((o) => !o)}
                aria-haspopup="menu"
                aria-expanded={menuOpen}
                className="px-3 py-2 rounded-full text-xs text-[#d6d3d1] hover:bg-[#292524] transition-colors cursor-pointer flex items-center gap-1.5"
              >
                {frequency === 'off' ? <BellOff size={14} /> : <Bell size={14} />}
                {frequency === 'off' ? 'Remind me' : `Reminders: ${frequency}`}
              </button>
              {menuOpen && (
                <div
                  role="menu"
                  className="absolute left-0 top-full mt-2 z-20 w-60 rounded-xl border border-[#373433] bg-[#1f1b19] p-1.5 shadow-xl"
                >
                  {FREQUENCIES.map((f) => (
                    <button
                      key={f.value}
                      type="button"
                      role="menuitemradio"
                      aria-checked={frequency === f.value}
                      onClick={() => void chooseFrequency(f.value)}
                      className={`w-full text-left px-3 py-2 rounded-lg text-xs cursor-pointer transition-colors ${
                        frequency === f.value ? 'bg-[#292524] text-[#f5f5f4]' : 'text-[#d6d3d1] hover:bg-[#292524]'
                      }`}
                    >
                      <span className="block font-medium">{f.label}</span>
                      <span className="block text-[11px] text-[#a8a29e]">{f.hint}</span>
                    </button>
                  ))}
                  <p className="px-3 pt-1.5 pb-1 text-[11px] text-[#78716c]">Never before 9 am or after 8 pm.</p>
                  {blocked && (
                    <p role="alert" className="px-3 pb-1.5 text-[11px] text-amber-300">
                      Notifications are blocked. Allow them in your system settings, then try again.
                    </p>
                  )}
                </div>
              )}
            </div>

            <button
              type="button"
              onClick={() => void neverAgain()}
              className="px-3 py-2 rounded-full text-xs text-[#a8a29e] hover:text-[#f5f5f4] hover:bg-[#292524] transition-colors cursor-pointer flex items-center gap-1.5"
            >
              <EyeOff size={14} />
              Don't show this again
            </button>
          </div>
        </div>
      </div>

      <button
        type="button"
        onClick={notToday}
        aria-label="Not today"
        title="Not today"
        className="absolute top-3 right-3 w-8 h-8 rounded-full flex items-center justify-center text-[#78716c] hover:text-[#f5f5f4] hover:bg-[#23201e] transition-colors cursor-pointer"
      >
        <X size={16} />
      </button>
    </section>
  );
};
