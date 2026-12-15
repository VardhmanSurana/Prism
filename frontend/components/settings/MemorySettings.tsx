import React, { useEffect, useState } from 'react';
import { Bell, CalendarHeart, RotateCcw } from 'lucide-react';
import {
  ReminderFrequency,
  fetchHiddenCount,
  getReminderPrefs,
  restoreHiddenMemories,
  sendTestReminder,
  setReminderFrequency,
} from '@/services/memoryReminders';

const OPTIONS: { value: ReminderFrequency; label: string; hint: string }[] = [
  { value: 'off', label: 'Off', hint: 'No reminders. The memory still shows on the home screen.' },
  { value: 'weekly', label: 'Weekly', hint: 'At most one reminder a week.' },
  { value: 'daily', label: 'Daily', hint: 'Only on real anniversaries, like "3 years ago today".' },
];

/**
 * MemorySettings - Reminder frequency, a test notification, and bringing back
 * memories the user hid. Reachable even when the home-screen card is hidden.
 */
export const MemorySettings: React.FC = () => {
  const [frequency, setFrequency] = useState<ReminderFrequency>(() => getReminderPrefs().frequency);
  const [hidden, setHidden] = useState<number | null>(null);
  const [message, setMessage] = useState<{ tone: 'ok' | 'warn'; text: string } | null>(null);

  useEffect(() => {
    fetchHiddenCount()
      .then(setHidden)
      .catch(() => setHidden(null));
  }, []);

  const choose = async (value: ReminderFrequency) => {
    setMessage(null);
    if ((await setReminderFrequency(value)) === 'blocked') {
      setMessage({ tone: 'warn', text: 'Notifications are blocked. Allow them in your system settings, then try again.' });
      return;
    }
    setFrequency(value);
  };

  const test = async () => {
    setMessage(
      (await sendTestReminder())
        ? { tone: 'ok', text: 'Sent. Check your notifications.' }
        : { tone: 'warn', text: 'Notifications are blocked. Allow them in your system settings, then try again.' }
    );
  };

  const restore = async () => {
    try {
      const n = await restoreHiddenMemories();
      setHidden(0);
      setMessage({ tone: 'ok', text: n === 1 ? '1 memory is back.' : `${n} memories are back.` });
    } catch {
      setMessage({ tone: 'warn', text: "Couldn't bring hidden memories back. Try again." });
    }
  };

  return (
    <div className="space-y-6">
      <div className="p-5 rounded-2xl bg-[#211f1e] border border-white/5">
        <div className="flex items-center gap-2 mb-1">
          <Bell size={15} className="text-[#a8a29e]" />
          <h3 className="font-serif text-lg text-[#f5f0ed]">Memory reminders</h3>
        </div>
        <p className="text-xs text-[#a8a29e] mb-4">
          A gentle notification about today&apos;s memory. Never before 9 am or after 8 pm, never the same memory
          twice, and only while Prism is open.
        </p>
        <div role="radiogroup" aria-label="Reminder frequency" className="grid gap-2 sm:grid-cols-3">
          {OPTIONS.map((o) => (
            <button
              key={o.value}
              type="button"
              role="radio"
              aria-checked={frequency === o.value}
              onClick={() => void choose(o.value)}
              className={`text-left p-3 rounded-xl border transition-colors cursor-pointer ${
                frequency === o.value
                  ? 'border-[#d6d3d1]/40 bg-[#2c2928] text-[#f5f5f4]'
                  : 'border-white/5 bg-[#1a1817] text-[#d6d3d1] hover:bg-[#262321]'
              }`}
            >
              <span className="block text-sm font-medium">{o.label}</span>
              <span className="block text-[11px] text-[#a8a29e] mt-0.5">{o.hint}</span>
            </button>
          ))}
        </div>
        <button
          type="button"
          onClick={() => void test()}
          className="mt-4 px-3 py-1.5 rounded-full text-xs text-[#d6d3d1] border border-white/10 hover:bg-[#2c2928] transition-colors cursor-pointer"
        >
          Send a test reminder
        </button>
      </div>

      <div className="p-5 rounded-2xl bg-[#211f1e] border border-white/5">
        <div className="flex items-center gap-2 mb-1">
          <CalendarHeart size={15} className="text-[#a8a29e]" />
          <h3 className="font-serif text-lg text-[#f5f0ed]">Hidden memories</h3>
        </div>
        <p className="text-xs text-[#a8a29e] mb-4">
          {hidden === null
            ? 'Memories you chose not to see again stay hidden from the home screen and reminders.'
            : hidden === 0
              ? 'You haven’t hidden any memories.'
              : `You’ve hidden ${hidden} ${hidden === 1 ? 'memory' : 'memories'} from the home screen and reminders.`}
        </p>
        <button
          type="button"
          disabled={!hidden}
          onClick={() => void restore()}
          className="px-3 py-1.5 rounded-full text-xs text-[#d6d3d1] border border-white/10 hover:bg-[#2c2928] disabled:opacity-40 disabled:cursor-not-allowed transition-colors cursor-pointer flex items-center gap-1.5"
        >
          <RotateCcw size={13} />
          Show hidden memories again
        </button>
      </div>

      {message && (
        <p role="status" className={`text-xs ${message.tone === 'ok' ? 'text-emerald-300' : 'text-amber-300'}`}>
          {message.text}
        </p>
      )}
    </div>
  );
};
