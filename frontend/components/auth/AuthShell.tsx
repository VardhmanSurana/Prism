import { AlertCircle, X } from 'lucide-react';
import { useEffect, useState, type ReactNode } from 'react';

export const FIELD_CLASS =
  'w-full bg-white/[0.06] border border-white/15 rounded-xl px-4 py-3 text-sm text-white placeholder:text-gray-400 focus:border-blue-400 focus:ring-2 focus:ring-blue-500/25 focus:outline-none transition-colors';

export const LABEL_CLASS = 'text-xs font-medium text-blue-100/80 block mb-1.5';

export const SUBMIT_CLASS =
  'w-full py-3 rounded-2xl bg-gradient-to-b from-blue-500 to-blue-600 hover:from-blue-400 hover:to-blue-500 text-white text-xs font-semibold shadow-lg shadow-blue-600/30 border border-blue-400/25 transition-all disabled:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-300/70';

export const LINK_CLASS = 'text-center text-xs text-blue-300/75 hover:text-blue-200 w-full transition-colors';

/**
 * The card the vault lock screen already uses, so signing in to a server looks
 * like the rest of Prism rather than like a different product.
 */
export const AuthShell = ({
  icon,
  title,
  subtitle,
  error,
  children,
  footer,
}: {
  icon: ReactNode;
  title: string;
  subtitle: ReactNode;
  error?: string;
  children: ReactNode;
  footer?: ReactNode;
}) => {
  const [dismissedError, setDismissedError] = useState<string | null>(null);

  useEffect(() => {
    setDismissedError(null);
  }, [error]);

  const showToast = Boolean(error && error !== dismissedError);

  return (
    <div className="flex items-center justify-center h-full w-full px-4 py-8 relative overflow-hidden bg-[#070b14]">
      {/* Ambient blue light orbs for frosted glass refraction */}
      <div className="absolute top-1/4 left-1/2 -translate-x-1/2 -translate-y-1/2 w-[460px] h-[460px] rounded-full bg-blue-500/20 blur-[130px] pointer-events-none" />
      <div className="absolute bottom-1/4 right-1/3 w-[320px] h-[320px] rounded-full bg-sky-400/15 blur-[120px] pointer-events-none" />

      {showToast && error && (
        <div
          role="region"
          aria-label="Notifications"
          className="fixed bottom-6 right-6 z-50 max-w-[90vw] w-80"
        >
          <div
            role="alert"
            className="flex items-start justify-between gap-3 px-4 py-3 rounded-xl bg-red-700 border border-red-500 text-white shadow-2xl"
          >
            <div className="flex items-start gap-2.5 min-w-0">
              <AlertCircle size={16} className="shrink-0 mt-0.5 text-white" aria-hidden="true" />
              <span className="text-xs font-medium leading-relaxed break-words">{error}</span>
            </div>
            <button
              type="button"
              onClick={() => setDismissedError(error)}
              aria-label="Dismiss notification"
              className="shrink-0 p-1 rounded-md text-red-100 hover:text-white hover:bg-red-600 transition-colors"
            >
              <X size={14} aria-hidden="true" />
            </button>
          </div>
        </div>
      )}

      <div className="w-full max-w-md bg-white/[0.06] backdrop-blur-2xl backdrop-saturate-150 border border-white/15 rounded-3xl p-8 shadow-[0_24px_80px_rgba(0,0,0,0.6),inset_0_1px_0_rgba(255,255,255,0.14)] relative z-10 animate-agent-pop">
        <div className="flex flex-col items-center text-center mb-8">
          <div className="w-16 h-16 bg-white/[0.07] backdrop-blur-md border border-white/15 rounded-2xl flex items-center justify-center text-blue-400 shadow-inner mb-4">
            {icon}
          </div>
          <h2 className="text-2xl font-bold text-white tracking-tight">{title}</h2>
          <p className="text-xs text-blue-100/65 mt-2 max-w-xs leading-relaxed">{subtitle}</p>
        </div>

        {children}

        {footer && <div className="mt-6 space-y-2">{footer}</div>}
      </div>
    </div>
  );
};
