import { useEffect, useState } from 'react';

/**
 * Ticks a server-supplied cooldown down for display. `start` is the value the
 * API sent; the count is anchored to a deadline rather than decremented, so a
 * background tab that throttles timers still shows the right number when it
 * comes back.
 */
export const useCountdown = (start: number): number => {
  const [remaining, setRemaining] = useState(0);

  useEffect(() => {
    if (start <= 0) {
      setRemaining(0);
      return;
    }
    const deadline = Date.now() + start * 1000;
    setRemaining(start);
    const timer = window.setInterval(() => {
      const left = Math.max(0, Math.round((deadline - Date.now()) / 1000));
      setRemaining(left);
      if (left === 0) window.clearInterval(timer);
    }, 1000);
    return () => window.clearInterval(timer);
  }, [start]);

  return remaining;
};
