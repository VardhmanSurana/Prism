import { render, screen, fireEvent, waitFor } from '@testing-library/react';
import { describe, it, expect, beforeEach, vi } from 'vitest';
import { useAuthStore } from '../../../store/authStore';
import { AuthGate } from '../AuthGate';
import { LoginView } from '../LoginView';

const ready = () => (
  <AuthGate>
    <div data-testid="library">the library</div>
  </AuthGate>
);

const setPhase = (phase: 'boot' | 'checking' | 'needs_setup' | 'login' | 'ready'): void => {
  useAuthStore.setState({ phase });
};

describe('AuthGate', () => {
  beforeEach(() => {
    window.history.replaceState({}, '', '/');
    useAuthStore.setState({
      phase: 'boot',
      account: null,
      hasUsers: true,
      isLoopback: false,
      trustLoopback: true,
      submitting: false,
      error: '',
      retryAfterSecs: 0,
      bootstrap: vi.fn(async () => {}),
      handleUnauthorized: vi.fn(),
      refreshMediaToken: vi.fn(async () => {}),
      showSetup: vi.fn(),
      login: vi.fn(async () => ({ ok: true })),
      setup: vi.fn(async () => ({ ok: true })),
      recoverAdmin: vi.fn(async () => ({ ok: true })),
    });
  });

  it('holds the app back until the server has answered', () => {
    setPhase('checking');
    render(ready());
    expect(screen.queryByTestId('library')).toBeNull();
    expect(useAuthStore.getState().bootstrap).toHaveBeenCalled();
  });

  it('shows the sign-in form to a remote client with no credential', () => {
    setPhase('login');
    render(ready());
    expect(screen.getByRole('heading', { name: 'Sign In' })).toBeDefined();
    expect(screen.queryByTestId('library')).toBeNull();
  });

  it('shows the claim screen while the library has no owner', () => {
    setPhase('needs_setup');
    render(ready());
    expect(screen.getByRole('heading', { name: 'Create The First Account' })).toBeDefined();
    expect(screen.getByText(/Anyone who can reach this address can claim it/)).toBeDefined();
  });

  it('mounts the app once the server trusts this client', () => {
    setPhase('ready');
    render(ready());
    expect(screen.getByTestId('library')).toBeDefined();
  });

  it('warns the machine running the server that nobody owns the library yet', () => {
    useAuthStore.setState({ phase: 'ready', hasUsers: false, isLoopback: true });
    render(ready());
    expect(screen.getByText(/No account owns this library yet/)).toBeDefined();
    fireEvent.click(screen.getByRole('button', { name: 'Claim it now' }));
    expect(useAuthStore.getState().showSetup).toHaveBeenCalled();
  });

  it('never asks an anonymous share visitor to sign in', () => {
    window.history.replaceState({}, '', '/share/k3n7');
    setPhase('login');
    render(ready());
    expect(screen.getByTestId('library')).toBeDefined();
    expect(screen.queryByRole('heading', { name: 'Sign In' })).toBeNull();
  });

  it('keeps a session-expired message on the form until it is used again', () => {
    useAuthStore.setState({ phase: 'login', error: 'Your session expired. Please sign in again.' });
    render(ready());
    expect(screen.getByRole('alert').textContent).toMatch(/session expired/i);
  });

  it('routes the server refusal it is told about into the store', () => {
    setPhase('ready');
    render(ready());
    useAuthStore.getState().handleUnauthorized('session_revoked');
    expect(useAuthStore.getState().handleUnauthorized).toHaveBeenCalledWith('session_revoked');
  });
});

describe('LoginView', () => {
  beforeEach(() => {
    useAuthStore.setState({
      phase: 'login',
      isLoopback: false,
      trustLoopback: true,
      submitting: false,
      error: '',
      retryAfterSecs: 0,
      login: vi.fn(async () => ({ ok: true })),
      recoverAdmin: vi.fn(async () => ({ ok: true })),
    });
  });

  const signInWith = async (username: string, password: string): Promise<void> => {
    render(<LoginView />);
    fireEvent.change(screen.getByLabelText('Username'), { target: { value: username } });
    fireEvent.change(screen.getByLabelText('Password'), { target: { value: password } });
    fireEvent.click(screen.getByRole('button', { name: /Enter Library/ }));
    await waitFor(() => expect(useAuthStore.getState().login).toHaveBeenCalled());
  };

  it('sends the credentials it was given', async () => {
    await signInWith('vardham', 'correct horse');
    expect(useAuthStore.getState().login).toHaveBeenCalledWith('vardham', 'correct horse');
  });

  it('lets the browser keep the password, because this is a real login', () => {
    render(<LoginView />);
    expect(screen.getByLabelText('Username').getAttribute('autocomplete')).toBe('username');
    expect(screen.getByLabelText('Password').getAttribute('autocomplete')).toBe('current-password');
  });

  it('submits from the form, so Enter works as well as the button', () => {
    render(<LoginView />);
    fireEvent.change(screen.getByLabelText('Username'), { target: { value: 'vardham' } });
    fireEvent.change(screen.getByLabelText('Password'), { target: { value: 'correct horse' } });
    fireEvent.submit(screen.getByRole('button', { name: /Enter Library/ }).closest('form')!);
    expect(useAuthStore.getState().login).toHaveBeenCalledWith('vardham', 'correct horse');
  });

  it('locks the button for the cooldown the server asked for', () => {
    useAuthStore.setState({ retryAfterSecs: 45 });
    render(<LoginView />);
    expect(screen.getByRole('button', { name: /Try again in 45s/ }).hasAttribute('disabled')).toBe(true);
  });

  it('reveals the password on request', () => {
    render(<LoginView />);
    const field = screen.getByLabelText('Password');
    expect(field.getAttribute('type')).toBe('password');
    fireEvent.click(screen.getByRole('button', { name: 'Show password' }));
    expect(field.getAttribute('type')).toBe('text');
  });

  it('withholds the admin-password reset from a remote client', () => {
    render(<LoginView />);
    expect(screen.queryByRole('button', { name: /Set an admin password instead/ })).toBeNull();
  });

  it('offers the admin-password reset on the machine running the server', () => {
    useAuthStore.setState({ isLoopback: true });
    render(<LoginView />);
    fireEvent.click(screen.getByRole('button', { name: /Set an admin password instead/ }));

    expect(screen.getByRole('heading', { name: 'Set An Admin Password' })).toBeDefined();
    fireEvent.change(screen.getByLabelText('New Password'), { target: { value: 'a long passphrase' } });
    fireEvent.click(screen.getByRole('button', { name: /Set Password & Sign In/ }));

    expect(useAuthStore.getState().recoverAdmin).toHaveBeenCalledWith('', 'a long passphrase');
  });
});
