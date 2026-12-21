import React from 'react';
import { describe, expect, it, vi, beforeEach } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';

import { SyncConflictsCard } from '../SyncConflictsCard';

const conflict = {
  entity_kind: 'photo',
  entity_id: 'entity-9',
  field: 'caption',
  current_value: '"sunset"',
  losing_value: '"sunrise"',
  losing_origin: 'phone-device-id',
  winning_origin: 'laptop-device-id',
};

const jsonResponse = (body: unknown, ok = true, status = 200) =>
  Promise.resolve({ ok, status, json: () => Promise.resolve(body) } as Response);

describe('SyncConflictsCard', () => {
  beforeEach(() => {
    vi.unstubAllGlobals();
  });

  it('says so when there is nothing to resolve', async () => {
    vi.stubGlobal('fetch', vi.fn(() => jsonResponse({ conflicts: [] })));
    render(<SyncConflictsCard />);
    expect(await screen.findByText(/No conflicts/)).toBeTruthy();
  });

  it('shows both sides of a conflict and keeps the other device value', async () => {
    const fetchMock = vi
      .fn()
      .mockImplementationOnce(() => jsonResponse({ conflicts: [conflict] }))
      .mockImplementationOnce(() => jsonResponse({ resolved: true }));
    vi.stubGlobal('fetch', fetchMock);
    render(<SyncConflictsCard />);

    // Both values are readable (JSON quotes stripped).
    expect(await screen.findByText('sunset')).toBeTruthy();
    expect(screen.getByText('sunrise')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: /Use this instead/ }));
    await waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(2));
    const [url, init] = fetchMock.mock.calls[1] as [string, RequestInit];
    expect(url).toMatch(/\/sync\/conflicts\/resolve$/);
    expect(JSON.parse(String(init.body))).toEqual({
      entity_kind: 'photo',
      entity_id: 'entity-9',
      field: 'caption',
      keep_losing: true,
    });
    // The resolved conflict leaves the list.
    await waitFor(() => expect(screen.queryByText('sunrise')).toBeNull());
  });

  it('reports a failed request instead of pretending it worked', async () => {
    vi.stubGlobal('fetch', vi.fn(() => jsonResponse({}, false, 500)));
    render(<SyncConflictsCard />);
    expect(await screen.findByText(/HTTP 500/)).toBeTruthy();
  });
});
