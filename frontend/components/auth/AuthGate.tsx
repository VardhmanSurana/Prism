import { useEffect } from 'react';
import { ShieldAlert } from 'lucide-react';
import { onUnauthorized } from '../../services/apiFetch';
import { useAuthStore } from '../../store/authStore';
import { LoadingSpinner } from '../LockedViewAuth/components/LoadingSpinner';
import { LoginView } from './LoginView';
import { SetupAccountView } from './SetupAccountView';

/** Thumbnails are cached for a day and the media credential lasts a week, so a
 * ten-minute check is far more often than the token can actually expire. */
const MEDIA_TOKEN_CHECK_MS = 10 * 60 * 1000;

/**
 * Anonymous share links are opened by people with no account, and the portal is
 * public by construction — signing them in first would defeat the link.
 * `/quicklook` deliberately is *not* bypassed: a remote quicklook window is a
 * remote client like any other.
 */
const isShareRoute = (): boolean =>
  typeof window !== 'undefined' && window.location.pathname.startsWith('/share/');

/**
 * Decides whether the app may mount at all. Everything above the library — the
 * gallery, the editor, the map — assumes a server that has answered for this
 * client, so the answer is resolved once here instead of in each view.
 */
export const AuthGate = ({ children }: { children: React.ReactNode }) => {
  const phase = useAuthStore((s) => s.phase);
  const hasUsers = useAuthStore((s) => s.hasUsers);
  const isLoopback = useAuthStore((s) => s.isLoopback);
  const bootstrap = useAuthStore((s) => s.bootstrap);
  const handleUnauthorized = useAuthStore((s) => s.handleUnauthorized);
  const refreshMediaToken = useAuthStore((s) => s.refreshMediaToken);
  const showSetup = useAuthStore((s) => s.showSetup);

  const bypass = isShareRoute();

  useEffect(() => {
    if (!bypass) void bootstrap();
  }, [bypass, bootstrap]);

  useEffect(() => {
    if (bypass) return;
    return onUnauthorized(handleUnauthorized);
  }, [bypass, handleUnauthorized]);

  useEffect(() => {
    if (bypass || phase !== 'ready') return;
    const timer = window.setInterval(() => void refreshMediaToken(), MEDIA_TOKEN_CHECK_MS);
    return () => window.clearInterval(timer);
  }, [bypass, phase, refreshMediaToken]);

  if (bypass) return <>{children}</>;

  if (phase === 'boot' || phase === 'checking') return <LoadingSpinner />;
  if (phase === 'needs_setup') return <SetupAccountView />;
  if (phase === 'login') return <LoginView />;

  return (
    <>
      {children}
      {phase === 'ready' && !hasUsers && isLoopback && (
        <div className="fixed bottom-6 left-1/2 -translate-x-1/2 z-40 max-w-[92vw]">
          <div className="flex items-center gap-3 px-4 py-3 rounded-2xl bg-surface border border-amber-500/20 shadow-2xl">
            <ShieldAlert size={16} className="text-amber-400 shrink-0" />
            <p className="text-xs text-gray-300 leading-relaxed">
              No account owns this library yet. Anyone who can reach this server can claim it.
            </p>
            <button
              type="button"
              onClick={showSetup}
              className="text-xs font-semibold text-amber-400 hover:text-amber-300 whitespace-nowrap"
            >
              Claim it now
            </button>
          </div>
        </div>
      )}
    </>
  );
};
