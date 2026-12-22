import { useState } from 'react';
import { ShieldCheck, UserPlus } from 'lucide-react';
import { getApiBase } from '../../constants';
import { useAuthStore } from '../../store/authStore';
import { AuthShell, FIELD_CLASS, LABEL_CLASS, SUBMIT_CLASS } from './AuthShell';

const MIN_PASSWORD = 8;

/**
 * First-run claim. Nobody has an account on this server yet. Remote clients
 * must present the setup code generated at first boot (and shown in the server
 * log / `setup-code.txt`); a browser on the server machine with loopback trust
 * on claims without one. The caveat stays on the screen rather than in a doc.
 */
export const SetupAccountView = () => {
  const [username, setUsername] = useState('');
  const [email, setEmail] = useState('');
  const [setupCode, setSetupCode] = useState('');
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [localError, setLocalError] = useState('');

  const error = useAuthStore((s) => s.error);
  const submitting = useAuthStore((s) => s.submitting);
  const setupTokenRequired = useAuthStore((s) => s.setupTokenRequired);
  const setup = useAuthStore((s) => s.setup);

  const handleSubmit = async (event: React.FormEvent) => {
    event.preventDefault();
    if (setupTokenRequired && !setupCode.trim()) {
      setLocalError('Enter the setup code shown on the server.');
      return;
    }
    if (password.length < MIN_PASSWORD) {
      setLocalError(`Use at least ${MIN_PASSWORD} characters.`);
      return;
    }
    if (password !== confirm) {
      setLocalError('The two passwords do not match.');
      return;
    }
    setLocalError('');
    await setup(username, password, email, setupCode);
  };

  const host = (() => {
    try {
      return new URL(getApiBase()).host;
    } catch {
      return getApiBase();
    }
  })();

  return (
    <AuthShell
      icon={<UserPlus size={28} />}
      title="Create The First Account"
      subtitle={
        <>
          <span className="text-gray-300">{host}</span> has no administrator yet. The account you
          create here owns the library.
        </>
      }
      error={localError || error}
      footer={
        <p className="text-center text-[10px] text-amber-400/80 leading-relaxed">
          {setupTokenRequired
            ? 'This server needs the setup code from its startup log (or setup-code.txt next to the database).'
            : 'Anyone who can reach this address can claim it. If other devices are on this network already, open Prism on the machine running the server and do this first.'}
        </p>
      }
    >
      <form onSubmit={handleSubmit} className="space-y-4">
        {setupTokenRequired && (
          <div>
            <label className={LABEL_CLASS} htmlFor="prism-setup-code">
              Setup Code
            </label>
            <input
              id="prism-setup-code"
              value={setupCode}
              onChange={(e) => setSetupCode(e.target.value)}
              placeholder="XXXX-XXXX"
              autoComplete="off"
              autoCapitalize="characters"
              spellCheck={false}
              required
              className={FIELD_CLASS}
            />
          </div>
        )}

        <div>
          <label className={LABEL_CLASS} htmlFor="prism-setup-username">
            Username
          </label>
          <input
            id="prism-setup-username"
            value={username}
            onChange={(e) => setUsername(e.target.value)}
            placeholder="Your name in Prism"
            autoComplete="username"
            autoFocus
            required
            className={FIELD_CLASS}
          />
        </div>

        <div>
          <label className={LABEL_CLASS} htmlFor="prism-setup-email">
            Email (optional)
          </label>
          <input
            id="prism-setup-email"
            type="email"
            value={email}
            onChange={(e) => setEmail(e.target.value)}
            placeholder="Only stored to identify the account"
            autoComplete="email"
            className={FIELD_CLASS}
          />
        </div>

        <div>
          <label className={LABEL_CLASS} htmlFor="prism-setup-password">
            Password
          </label>
          <input
            id="prism-setup-password"
            type="password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            placeholder={`At least ${MIN_PASSWORD} characters...`}
            autoComplete="new-password"
            required
            className={FIELD_CLASS}
          />
        </div>

        <div>
          <label className={LABEL_CLASS} htmlFor="prism-setup-confirm">
            Confirm Password
          </label>
          <input
            id="prism-setup-confirm"
            type="password"
            value={confirm}
            onChange={(e) => setConfirm(e.target.value)}
            placeholder="Repeat it"
            autoComplete="new-password"
            required
            className={FIELD_CLASS}
          />
        </div>

        <button
          type="submit"
          disabled={submitting}
          className={`${SUBMIT_CLASS} flex items-center justify-center gap-2`}
        >
          <ShieldCheck size={15} />
          <span>{submitting ? 'Claiming…' : 'Claim This Library'}</span>
        </button>
      </form>
    </AuthShell>
  );
};
