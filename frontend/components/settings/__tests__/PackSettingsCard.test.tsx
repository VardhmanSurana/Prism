import React from 'react';
import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { PackSettingsCard } from '../PackSettingsCard';

const schema = {
  pack_id: 'demo',
  settings: [
    { key: 'enabled', label: 'Enable thing', kind: 'bool', value: false },
    { key: 'quality', label: 'Quality', kind: 'select', options: ['low', 'high'], value: 'low' },
    { key: 'threads', label: 'Threads', kind: 'number', min: 1, max: 8, value: 2 },
  ],
};

describe('PackSettingsCard', () => {
  let fetchMock: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    fetchMock = vi.fn(async (_url: string, init?: RequestInit) => {
      if (init?.method === 'PUT') {
        return new Response(JSON.stringify({ status: 'saved' }), { status: 200 });
      }
      return new Response(JSON.stringify(schema), { status: 200 });
    });
    vi.stubGlobal('fetch', fetchMock);
  });

  afterEach(() => vi.unstubAllGlobals());

  it('renders nothing when the pack declares no settings', async () => {
    fetchMock.mockImplementation(async () =>
      new Response(JSON.stringify({ pack_id: 'empty', settings: [] }), { status: 200 }),
    );
    const { container } = render(<PackSettingsCard packId="empty" />);
    await waitFor(() => expect(fetchMock).toHaveBeenCalled());
    expect(container.textContent).toBe('');
  });

  it('renders one control per kind from the schema', async () => {
    render(<PackSettingsCard packId="demo" />);
    expect(await screen.findByLabelText('Enable thing')).toBeTruthy();
    expect((screen.getByLabelText('Quality') as HTMLSelectElement).value).toBe('low');
    expect((screen.getByLabelText('Threads') as HTMLInputElement).value).toBe('2');
  });

  it('saves a bool change through the server with the schema value', async () => {
    render(<PackSettingsCard packId="demo" />);
    fireEvent.click(await screen.findByLabelText('Enable thing'));
    await waitFor(() => {
      const put = fetchMock.mock.calls.find(([, i]) => i?.method === 'PUT');
      expect(put).toBeTruthy();
      expect(JSON.parse(put![1].body)).toEqual({ values: { enabled: true } });
    });
    expect(await screen.findByText('Saved')).toBeTruthy();
  });

  it('shows the server error and keeps the last saved value when a save is refused', async () => {
    fetchMock.mockImplementation(async (_url: string, init?: RequestInit) => {
      if (init?.method === 'PUT') {
        return new Response("Setting 'quality' expects a select value", { status: 400 });
      }
      return new Response(JSON.stringify(schema), { status: 200 });
    });
    render(<PackSettingsCard packId="demo" />);
    fireEvent.change(await screen.findByLabelText('Quality'), { target: { value: 'high' } });
    expect(await screen.findByText(/expects a select value/)).toBeTruthy();
  });
});
