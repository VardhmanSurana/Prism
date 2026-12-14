import { useState } from 'react';
import { Eye, EyeOff, KeyRound, RefreshCw, ShieldCheck } from 'lucide-react';
import { getApiBase } from '../../constants';
import { useAuthStore } from '../../store/authStore';
import { PrismLogo } from '../ui/PrismLogo';
import { AuthShell, FIELD_CLASS, LABEL_CLASS, LINK_CLASS, SUBMIT_CLASS } from './AuthShell';
import { useCountdown } from './useCountdown';

const serverHost = (): string => {
  try {
    return new URL(getApiBase()).host;
  } catch {
    return getApiBase();
  }
};

/**
 * The sign-in screen for every client that is not the machine running the
 * server. A wrong password is an answer about this form, so the store keeps the
 * user here with a message instead of treating it as a logout.
 */
export const LoginView = () => {
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [showPassword, setShowPassword] = useState(false);
  const [recovering, setRecovering] = useState(false);
  const [recoverName, setRecoverName] = useState('');
  const [recoverPassword, setRecoverPassword] = useState('');

  const phase = useAuthStore((s) => s.phase);
  const error = useAuthStore((s) => s.error);
  const submitting = useAuthStore((s) => s.submitting);
  const retryAfterSecs = useAuthStore((s) => s.retryAfterSecs);
  const isLoopback = useAuthStore((s) => s.isLoopback);
  const login = useAuthStore((s) => s.login);
  const recoverAdmin = useAuthStore((s) => s.recoverAdmin);
  const bootstrap = useAuthStore((s) => s.bootstrap);

  const remaining = useCountdown(retryAfterSecs);
  const coolingDown = remaining > 0;

  const handleSubmit = async (event: React.FormEvent) => {
    event.preventDefault();
    if (coolingDown || submitting) return;
    if (recovering) {
      const outcome = await recoverAdmin(recoverName, recoverPassword);
      if (outcome.ok) {
        setRecovering(false);
        setRecoverPassword('');
        if (outcome.username) setUsername(outcome.username);
      }
      return;
    }
    await login(username, password);
  };

  // Only the server's own machine can hand out an admin password; from anywhere
  // else there is nothing to offer but the sign-in form.
  const canRecover = isLoopback && phase === 'login' && !recovering;

  return (
    <AuthShell
      icon={recovering ? <KeyRound size={28} /> : <PrismLogo className="w-10 h-10" />}
      title={recovering ? 'Set An Admin Password' : 'Sign In'}
      subtitle={
        recovering ? (
          <>
            This Prism server has an account whose password was never shown to you.
            Choose a new one for <span className="text-gray-300">{serverHost()}</span> — every
            device signed in to that account is signed out.
          </>
        ) : (
          <>
            Enter your account to open the library on{' '}
            <span className="text-gray-300">{serverHost()}</span>.
          </>
        )
      }
      error={error}
      footer={
        canRecover ? (
          <button type="button" className={LINK_CLASS} onClick={() => setRecovering(true)}>
            Set an admin password instead
          </button>
        ) : recovering ? (
          <button type="button" className={LINK_CLASS} onClick={() => setRecovering(false)}>
            Back to sign in
          </button>
        ) : (
          <p className="text-center text-[10px] text-blue-100/50 leading-relaxed">
            Sessions last 30 days and are revoked the moment you sign out or change your password.
          </p>
        )
      }
    >
      <form onSubmit={handleSubmit} className="space-y-4">
        {error && error.includes("Can't reach the server") && (
          <div className="flex flex-col items-center gap-2 p-3 rounded-xl bg-white/[0.03] border border-white/5">
            <button
              type="button"
              onClick={() => void bootstrap()}
              disabled={submitting}
              className="inline-flex items-center gap-2 px-4 py-2 bg-blue-500/20 hover:bg-blue-500/30 text-blue-200 border border-blue-400/30 rounded-xl text-xs font-semibold uppercase tracking-wider transition-colors cursor-pointer"
            >
              <RefreshCw size={13} className={submitting ? 'animate-spin' : ''} />
              Retry Connection
            </button>
            <p className="text-[11px] text-gray-400 text-center leading-relaxed">
              Start the backend on port 8269 with <code className="text-gray-200">cargo run</code> or <code className="text-gray-200">./run-web.sh</code>.
            </p>
          </div>
        )}
        {recovering ? (
          <>
            <div>
              <label className={LABEL_CLASS} htmlFor="prism-recover-username">
                Account (optional)
              </label>
              <input
                id="prism-recover-username"
                value={recoverName}
                onChange={(e) => setRecoverName(e.target.value)}
                placeholder="admin, or leave blank for the first one"
                autoComplete="off"
                className={FIELD_CLASS}
              />
            </div>
            <div>
              <label className={LABEL_CLASS} htmlFor="prism-recover-password">
                New Password
              </label>
              <PasswordInput
                id="prism-recover-password"
                value={recoverPassword}
                onChange={setRecoverPassword}
                autoComplete="new-password"
                placeholder="At least 8 characters..."
              />
            </div>
          </>
        ) : (
          <>
            <div>
              <label className={LABEL_CLASS} htmlFor="prism-login-username">
                Username
              </label>
              <input
                id="prism-login-username"
                value={username}
                onChange={(e) => setUsername(e.target.value)}
                placeholder="Your Prism account"
                autoComplete="username"
                autoFocus
                required
                className={FIELD_CLASS}
              />
            </div>
            <div>
              <label className={LABEL_CLASS} htmlFor="prism-login-password">
                Password
              </label>
              <PasswordInput
                id="prism-login-password"
                value={password}
                onChange={setPassword}
                autoComplete="current-password"
                placeholder="Enter password..."
              />
            </div>
          </>
        )}

        <button
          type="submit"
          disabled={submitting || coolingDown}
          className={`${SUBMIT_CLASS} flex items-center justify-center gap-2`}
        >
          {recovering ? <KeyRound size={15} /> : <ShieldCheck size={15} />}
          <span>
            {submitting
              ? 'Working…'
              : coolingDown
                ? `Try again in ${remaining}s`
                : recovering
                  ? 'Set Password & Sign In'
                  : 'Enter Library'}
          </span>
        </button>
      </form>
    </AuthShell>
  );
};

const PasswordInput = ({
  id,
  value,
  onChange,
  autoComplete,
  placeholder,
}: {
  id: string;
  value: string;
  onChange: (value: string) => void;
  autoComplete: string;
  placeholder: string;
}) => {
  const [shown, setShown] = useState(false);
  return (
    <div className="relative">
      <input
        id={id}
        type={shown ? 'text' : 'password'}
        value={value}
        onChange={(e) => onChange(e.target.value)}
        placeholder={placeholder}
        autoComplete={autoComplete}
        required
        className={`${FIELD_CLASS} pr-11`}
      />
      <button
        type="button"
        onClick={() => setShown((prev) => !prev)}
        aria-label={shown ? 'Hide password' : 'Show password'}
        className="absolute right-3 top-1/2 -translate-y-1/2 text-gray-500 hover:text-gray-300"
      >
        {shown ? <EyeOff size={16} /> : <Eye size={16} />}
      </button>
    </div>
  );
};
