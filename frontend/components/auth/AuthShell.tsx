import { AlertCircle } from 'lucide-react';
import type { ReactNode } from 'react';

export const FIELD_CLASS =
  'w-full bg-surfaceHover border border-white/10 rounded-xl px-4 py-3 text-sm text-white placeholder:text-gray-600 focus:border-[#e5a93c] focus:outline-none';

export const LABEL_CLASS = 'text-xs font-medium text-gray-300 block mb-1.5';

export const SUBMIT_CLASS =
  'w-full py-3 rounded-2xl bg-[#e5a93c] hover:bg-[#d4972b] text-[#151312] text-xs font-semibold shadow-lg shadow-[#e5a93c]/20 transition-colors disabled:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-white/60';

export const LINK_CLASS = 'text-center text-xs text-gray-500 hover:text-gray-300 w-full';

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
}) => (
  <div className="flex items-center justify-center h-full w-full px-4 py-8 relative overflow-hidden bg-background">
    <div className="absolute top-1/4 left-1/2 -translate-x-1/2 -translate-y-1/2 w-[400px] h-[400px] rounded-full bg-primary/5 blur-[120px] pointer-events-none" />

    <div className="w-full max-w-md bg-surface border border-white/5 rounded-3xl p-8 shadow-2xl relative z-10 animate-agent-pop">
      <div className="flex flex-col items-center text-center mb-8">
        <div className="w-16 h-16 bg-surfaceHover border border-white/5 rounded-2xl flex items-center justify-center text-primary shadow-inner mb-4">
          {icon}
        </div>
        <h2 className="text-2xl font-bold text-white tracking-tight">{title}</h2>
        <p className="text-xs text-gray-400 mt-2 max-w-xs leading-relaxed">{subtitle}</p>
      </div>

      {error && (
        <div
          role="alert"
          className="p-3 mb-6 rounded-xl bg-rose-500/10 border border-rose-500/20 text-rose-400 text-xs flex items-center gap-2"
        >
          <AlertCircle size={15} className="shrink-0" />
          <span>{error}</span>
        </div>
      )}

      {children}

      {footer && <div className="mt-6 space-y-2">{footer}</div>}
    </div>
  </div>
);
