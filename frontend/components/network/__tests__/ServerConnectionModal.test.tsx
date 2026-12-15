import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { render, screen, fireEvent, waitFor } from '@testing-library/react';
import { ServerConnectionModal } from '../ServerConnectionModal';
import { useMobileStore } from '../../../store/mobileStore';
import { getApiBase } from '../../../constants';

describe('ServerConnectionModal pairing', () => {
  beforeEach(() => {
    localStorage.clear();
    useMobileStore.setState({
      serverUrl: 'http://127.0.0.1:8269',
      isPaired: false,
      pairingPin: '',
      backupQueue: [],
      isBackingUp: false,
      backupStatus: 'idle',
      backupProgress: 0,
      pendingCount: 0,
    });
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  const fillCustomServer = (url: string, pin: string) => {
    // The custom-address form only exists in the "remote server" tab.
    fireEvent.click(screen.getByText('Connect to my Prism'));
    fireEvent.change(screen.getByPlaceholderText('http://192.168.1.100:8269'), {
      target: { value: url },
    });
    fireEvent.change(screen.getByPlaceholderText('Pairing PIN shown on the server'), {
      target: { value: pin },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Pair' }));
  };

  it('only marks the device paired after the server accepts the pairing request', async () => {
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      status: 200,
      json: async () => ({ accepted: true, status: 'paired' }),
    });
    vi.stubGlobal('fetch', fetchMock);

    render(<ServerConnectionModal isOpen onClose={() => {}} />);
    fillCustomServer('http://192.168.1.50:8269', '1234');

    await waitFor(() => expect(fetchMock).toHaveBeenCalled());
    const [url, init] = fetchMock.mock.calls.find(
      (call) => String(call[0]).includes('/api/v1/lan/pair/request')
    )!;
    expect(url).toBe('http://192.168.1.50:8269/api/v1/lan/pair/request');
    const body = JSON.parse(init.body as string);
    expect(body.pin).toBe('1234');
    expect(body.device_type).toBe('mobile');
    expect(body.peer_id).toBeTruthy();

    await waitFor(() => expect(useMobileStore.getState().isPaired).toBe(true));
  });

  it('stays unpaired when the server refuses the PIN', async () => {
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      status: 200,
      json: async () => ({ accepted: false, error: 'Invalid PIN' }),
    });
    vi.stubGlobal('fetch', fetchMock);

    render(<ServerConnectionModal isOpen onClose={() => {}} />);
    fillCustomServer('http://192.168.1.50:8269', 'wrong');

    await waitFor(() => expect(screen.getByText(/Pairing refused: Invalid PIN/)).toBeTruthy());
    expect(useMobileStore.getState().isPaired).toBe(false);
    expect(getApiBase()).toBe('http://127.0.0.1:8269');
  });

  it('stays unpaired when the server is unreachable', async () => {
    const fetchMock = vi.fn().mockRejectedValue(new Error('Network down'));
    vi.stubGlobal('fetch', fetchMock);

    render(<ServerConnectionModal isOpen onClose={() => {}} />);
    fillCustomServer('http://192.168.1.50:8269', '1234');

    await waitFor(() => expect(screen.getByText(/Could not pair with/)).toBeTruthy());
    expect(useMobileStore.getState().isPaired).toBe(false);
  });
});
