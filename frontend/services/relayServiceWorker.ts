/**
 * Bridges the active relay configuration to the service worker so <img> and
 * <video> tags pointing at the home server stream through the same encrypted
 * tunnel as fetch() calls.
 */
import type { RelayClientConfig } from './relayClient';

export async function syncRelayServiceWorker(config: RelayClientConfig | null): Promise<void> {
  if (typeof navigator === 'undefined' || !('serviceWorker' in navigator)) return;
  try {
    const registration = await navigator.serviceWorker.register('/sw.js', { scope: '/' });
    const worker = registration.active || registration.waiting || registration.installing;
    if (!worker) return;
    const send = () => {
      worker.postMessage(
        config
          ? { type: 'PRISM_RELAY_CONFIG', config }
          : { type: 'PRISM_RELAY_DISCONNECT' },
      );
    };
    if (worker.state === 'activated') send();
    else worker.addEventListener('statechange', () => worker.state === 'activated' && send(), { once: true });
  } catch {
    // Service workers require a secure context; fetch() still works over relay.
  }
}
