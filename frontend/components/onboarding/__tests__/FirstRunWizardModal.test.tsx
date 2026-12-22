import React from 'react';
import { render, screen, fireEvent, waitFor } from '@testing-library/react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { FirstRunWizardModal } from '../FirstRunWizardModal';

vi.mock('qrcode', () => ({
  default: {
    toDataURL: vi.fn().mockResolvedValue('data:image/png;base64,AAAA'),
  },
}));

vi.mock('../../../services/FileFolderBrowserService', () => ({
  openFileFolderBrowser: vi.fn().mockResolvedValue({ paths: [] }),
}));

const jsonResponse = (body: unknown) =>
  new Response(JSON.stringify(body), {
    status: 200,
    headers: { 'Content-Type': 'application/json' },
  });

describe('FirstRunWizardModal', () => {
  let fetchMock: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    localStorage.clear();
    fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      const method = init?.method ?? 'GET';
      if (url.endsWith('/api/v1/settings/onboarding') && method === 'POST') {
        return jsonResponse({ status: 'success' });
      }
      if (url.endsWith('/api/v1/settings/onboarding')) {
        return jsonResponse({ completed: false });
      }
      if (url.endsWith('/api/v1/models')) {
        return jsonResponse({
          models: [
            {
              id: 'siglip2',
              name: 'SigLIP 2',
              is_downloaded: false,
              total_size_bytes: 500_000_000,
            },
            {
              id: 'face_id',
              name: 'Face ID',
              is_downloaded: true,
              total_size_bytes: 100_000_000,
            },
          ],
        });
      }
      if (url.endsWith('/api/v1/models/progress')) {
        return jsonResponse({ progress: {} });
      }
      if (url.includes('/api/v1/models/download/')) {
        return jsonResponse({ status: 'started' });
      }
      if (url.endsWith('/api/v1/lan/network-info')) {
        return jsonResponse({ local_ip: '192.168.1.20', port: 8269 });
      }
      if (url.endsWith('/api/v1/settings/telemetry')) {
        return jsonResponse({ enabled: false, sample_rate: 1, response_logging: false });
      }
      return jsonResponse({});
    });
    vi.stubGlobal('fetch', fetchMock);
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('finishing marks onboarding complete on the server and locally', async () => {
    const onComplete = vi.fn();
    render(<FirstRunWizardModal isOpen={true} onComplete={onComplete} />);

    fireEvent.click(screen.getByText('Finish Setup'));

    await waitFor(() => expect(onComplete).toHaveBeenCalled());
    expect(localStorage.getItem('prism_onboarding_completed')).toBe('true');
    const onboardingCall = fetchMock.mock.calls.find(
      ([url, init]) =>
        String(url).endsWith('/api/v1/settings/onboarding') &&
        (init as RequestInit | undefined)?.method === 'POST'
    );
    expect(onboardingCall).toBeTruthy();
    const body = JSON.parse(String((onboardingCall![1] as RequestInit).body));
    expect(body.completed).toBe(true);
  });

  it('lists recommended models and starts their download', async () => {
    render(<FirstRunWizardModal isOpen={true} onComplete={vi.fn()} />);

    expect(await screen.findByText('SigLIP 2')).toBeTruthy();
    expect(screen.getByText('Downloaded')).toBeTruthy();

    fireEvent.click(screen.getByText('Download recommended models'));

    await waitFor(() => {
      const call = fetchMock.mock.calls.find(([url]) =>
        String(url).endsWith('/api/v1/models/download/siglip2')
      );
      expect(call).toBeTruthy();
      expect((call![1] as RequestInit).method).toBe('POST');
    });
  });

  it('shows the phone connection URL and QR code', async () => {
    render(<FirstRunWizardModal isOpen={true} onComplete={vi.fn()} />);

    expect(await screen.findByText('http://192.168.1.20:8269')).toBeTruthy();
    const qr = await screen.findByAltText('QR code for http://192.168.1.20:8269');
    expect(qr.getAttribute('src')).toBe('data:image/png;base64,AAAA');
  });
});
