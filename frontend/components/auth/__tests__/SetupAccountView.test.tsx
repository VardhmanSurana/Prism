import { render, screen, fireEvent, waitFor } from '@testing-library/react';
import { describe, it, expect, beforeEach, vi } from 'vitest';
import { useAuthStore } from '../../../store/authStore';
import { SetupAccountView } from '../SetupAccountView';

describe('SetupAccountView', () => {
  beforeEach(() => {
    useAuthStore.setState({
      phase: 'needs_setup',
      hasUsers: false,
      isLoopback: false,
      trustLoopback: true,
      setupTokenRequired: false,
      submitting: false,
      error: '',
      retryAfterSecs: 0,
      setup: vi.fn(async () => ({ ok: true })),
    });
  });

  it('hides the setup code field when this client does not need one', () => {
    render(<SetupAccountView />);
    expect(screen.queryByLabelText('Setup Code')).toBeNull();
  });

  it('requires and forwards the setup code when the server asks for one', async () => {
    useAuthStore.setState({ setupTokenRequired: true });
    render(<SetupAccountView />);
    expect(screen.getByLabelText('Setup Code')).toBeDefined();

    fireEvent.change(screen.getByLabelText('Username'), { target: { value: 'vardham' } });
    fireEvent.change(screen.getByLabelText('Password'), { target: { value: 'a long passphrase' } });
    fireEvent.change(screen.getByLabelText('Confirm Password'), {
      target: { value: 'a long passphrase' },
    });
    fireEvent.click(screen.getByRole('button', { name: /Claim This Library/ }));

    // Without a code, the required field blocks submission before any request.
    expect(useAuthStore.getState().setup).not.toHaveBeenCalled();

    fireEvent.change(screen.getByLabelText('Setup Code'), { target: { value: 'ABCD-EFGH' } });
    fireEvent.click(screen.getByRole('button', { name: /Claim This Library/ }));
    await waitFor(() => expect(useAuthStore.getState().setup).toHaveBeenCalled());
    expect(useAuthStore.getState().setup).toHaveBeenCalledWith(
      'vardham',
      'a long passphrase',
      '',
      'ABCD-EFGH',
    );
  });
});
