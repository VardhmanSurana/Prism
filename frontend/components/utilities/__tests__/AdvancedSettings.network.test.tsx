import React from 'react';
import { render, screen, fireEvent, waitFor } from '@testing-library/react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { AdvancedSettings } from '../AdvancedSettings';

vi.mock('@/services/settingsRegistry', () => ({
  settingsRegistry: {
    resolveAll: () => [],
    subscribe: () => () => {},
    exportSanitized: () => '{}',
    importValidated: () => ({ success: true, importedCount: 0, errors: [] }),
    resetUserValue: vi.fn(),
    setUserValue: vi.fn(),
  },
}));

const jsonResponse = (body: unknown) =>
  new Response(JSON.stringify(body), {
    status: 200,
    headers: { 'Content-Type': 'application/json' },
  });

const baseConfig = {
  updater_enabled: true,
  updater_check_interval_minutes: 720,
  thumb_quality: 'balanced',
  thumb_format: 'jpeg',
  relay_url: null,
  relay_device: null,
  worker_concurrency: 2,
  allowed_origins: [],
  whisper_model: null,
  embedding_model: null,
  semantic_max_distance: null,
  packs_dir: null,
};

describe('AdvancedSettings — Server & Network card', () => {
  let fetchMock: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      const method = init?.method ?? 'GET';
      if (url.endsWith('/api/v1/settings/advanced') && method === 'POST') {
        return jsonResponse({ ok: true });
      }
      if (url.endsWith('/api/v1/settings/advanced')) {
        return jsonResponse({
          config: baseConfig,
          secrets: { api_key_masked: '', relay_token_masked: '', relay_token_set: false },
          vault_initialized: true,
          backend: 'rust-axum',
          port: 8269,
        });
      }
      if (url.endsWith('/api/v1/settings/relay/test')) {
        return jsonResponse({ ok: true, message: 'Relay endpoint reachable (HTTP 200)' });
      }
      return jsonResponse({});
    });
    vi.stubGlobal('fetch', fetchMock);
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('renders the network card and saves relay + concurrency values', async () => {
    render(<AdvancedSettings />);

    expect(await screen.findByText(/Server & Network/)).toBeTruthy();

    const relayUrl = screen.getByPlaceholderText('wss://relay.example.com');
    fireEvent.change(relayUrl, { target: { value: 'wss://relay.example.com' } });

    const device = screen.getByPlaceholderText('prism');
    fireEvent.change(device, { target: { value: 'studio' } });

    const token = screen.getByPlaceholderText('Token issued by your relay server');
    fireEvent.change(token, { target: { value: 'relay-token-1' } });

    const concurrency = screen
      .getByText('Worker concurrency (1–64)')
      .parentElement!.querySelector('input')!;
    fireEvent.change(concurrency, { target: { value: '6' } });

    const origins = screen.getByPlaceholderText(
      'https://photos.example.com, http://192.168.1.10:3005'
    );
    fireEvent.change(origins, { target: { value: 'https://photos.example.com, *' } });

    fireEvent.click(screen.getByText('Save Advanced Settings'));

    await waitFor(() => {
      const post = fetchMock.mock.calls.find(
        ([url, init]) =>
          String(url).endsWith('/api/v1/settings/advanced') &&
          (init as RequestInit | undefined)?.method === 'POST'
      );
      expect(post).toBeTruthy();
      const body = JSON.parse(String((post![1] as RequestInit).body));
      expect(body.config.worker_concurrency).toBe(6);
      expect(body.config.relay_url).toBe('wss://relay.example.com');
      expect(body.config.relay_device).toBe('studio');
      expect(body.config.allowed_origins).toEqual(['https://photos.example.com', '*']);
      expect(body.relay_token).toBe('relay-token-1');
    });
  });

  it('tests the saved relay and shows the result', async () => {
    render(<AdvancedSettings />);
    await screen.findByText(/Server & Network/);

    fireEvent.click(screen.getByText('Test relay'));

    expect(await screen.findByText('Relay endpoint reachable (HTTP 200)')).toBeTruthy();
  });
});
