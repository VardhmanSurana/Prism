import React from 'react';
import { beforeEach, afterEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen } from '@testing-library/react';
import { RestoreBackupCard, type RestorePlan } from '../RestoreBackupCard';

const plan: RestorePlan = {
  destination: 's3',
  files: 3,
  already_present: 1,
  items: [
    {
      content_sha256: 'a'.repeat(64),
      file_name: 'one.jpg',
      mime_type: 'image/jpeg',
      file_size: 1000,
      part_total: 1,
      parts_uploaded: 1,
      already_present: true,
    },
    {
      content_sha256: 'b'.repeat(64),
      file_name: 'two.jpg',
      mime_type: 'image/jpeg',
      file_size: 2000,
      part_total: 1,
      parts_uploaded: 1,
      already_present: false,
    },
    {
      content_sha256: 'c'.repeat(64),
      file_name: 'three.jpg',
      mime_type: 'image/jpeg',
      file_size: 3000,
      part_total: 2,
      parts_uploaded: 2,
      already_present: false,
    },
  ],
};

const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

const flush = async (ms = 0) => {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
};

describe('RestoreBackupCard', () => {
  let fetchMock: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    vi.useFakeTimers();
    fetchMock = vi.fn(async (url: string) => {
      if (String(url).endsWith('/restore/plan')) return json(plan);
      throw new Error(`Unexpected fetch: ${url}`);
    });
    vi.stubGlobal('fetch', fetchMock);
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it('shows backup counts, ready files and incomplete uploads', async () => {
    const partialPlan: RestorePlan = {
      ...plan,
      items: plan.items.map((item, index) =>
        index === 2 ? { ...item, parts_uploaded: 1 } : item,
      ),
    };
    fetchMock.mockImplementation(async () => json(partialPlan));

    render(<RestoreBackupCard destination="s3" />);
    await flush();

    expect(
      screen.getByText('3 file(s) in backup, 1 already in library.'),
    ).toBeTruthy();
    expect(screen.getByText('1 file(s) ready to restore.')).toBeTruthy();
    expect(screen.getByText(/1 file\(s\) have missing parts/)).toBeTruthy();
    expect(fetchMock.mock.calls[0][0]).toContain('/backups/s3/restore/plan');
  });

  it('confirms before starting, polls progress and shows the final summary', async () => {
    const polls = [
      json({
        id: 7,
        destination: 's3',
        status: 'running',
        total: 2,
        done: 1,
        skipped: 0,
        failed: 0,
        bytes_restored: 2048,
        current_file: 'c'.repeat(64),
        last_error: null,
        cancel_requested: false,
      }),
      json({
        id: 7,
        destination: 's3',
        status: 'completed',
        total: 2,
        done: 2,
        skipped: 1,
        failed: 0,
        bytes_restored: 4096,
        current_file: null,
        last_error: null,
        cancel_requested: false,
      }),
    ];
    fetchMock.mockImplementation(async (url: string, init?: RequestInit) => {
      const path = String(url);
      if (path.endsWith('/restore/plan')) return json(plan);
      if (path.endsWith('/restore') && init?.method === 'POST') return json({ job_id: 7, status: 'running' });
      if (path.endsWith('/restore/7')) return polls.shift() ?? polls[0];
      throw new Error(`Unexpected fetch: ${path}`);
    });

    render(<RestoreBackupCard destination="s3" />);
    await flush();

    fireEvent.click(screen.getByRole('button', { name: /Restore missing files/ }));
    expect(screen.getByRole('dialog', { name: 'Confirm restore' })).toBeTruthy();
    expect(fetchMock).not.toHaveBeenCalledWith(
      expect.stringContaining('/restore'),
      expect.objectContaining({ method: 'POST' }),
    );

    fireEvent.click(screen.getByRole('button', { name: /Restore now/ }));
    await flush();
    expect(screen.getByText('Restoring 0 of 2 file(s)…')).toBeTruthy();

    await flush(500);
    expect(screen.getByText('Restoring 1 of 2 file(s)…')).toBeTruthy();

    await flush(1100);
    expect(screen.getByText(/Restore completed: 2 restored, 1 skipped, 0 failed, 4.0 KB/)).toBeTruthy();
  });

  it('can cancel a running restore', async () => {
    fetchMock.mockImplementation(async (url: string, init?: RequestInit) => {
      const path = String(url);
      if (path.endsWith('/restore/plan')) return json(plan);
      if (path.endsWith('/restore') && init?.method === 'POST') return json({ job_id: 9, status: 'running' });
      if (path.endsWith('/restore/9/cancel') && init?.method === 'POST') {
        return json({ job_id: 9, cancel_requested: true });
      }
      if (path.endsWith('/restore/9')) {
        return json({
          id: 9,
          destination: 'webdav',
          status: 'running',
          total: 2,
          done: 0,
          skipped: 0,
          failed: 0,
          bytes_restored: 0,
          current_file: null,
          last_error: null,
          cancel_requested: false,
        });
      }
      throw new Error(`Unexpected fetch: ${path}`);
    });

    render(<RestoreBackupCard destination="webdav" />);
    await flush();
    fireEvent.click(screen.getByRole('button', { name: /Restore missing files/ }));
    fireEvent.click(screen.getByRole('button', { name: /Restore now/ }));
    await flush();
    fireEvent.click(screen.getByRole('button', { name: /Stop restore/ }));
    await flush();

    expect(
      fetchMock.mock.calls.some(([url, init]) =>
        String(url).endsWith('/backups/webdav/restore/9/cancel') && init?.method === 'POST',
      ),
    ).toBe(true);
    expect(screen.getByText('Restore will stop after the current file.')).toBeTruthy();
  });

  it('disables the restore button when every file is already present', async () => {
    const existingPlan: RestorePlan = {
      ...plan,
      already_present: 3,
      items: plan.items.map((item) => ({ ...item, already_present: true })),
    };
    fetchMock.mockImplementation(async () => json(existingPlan));

    render(<RestoreBackupCard destination="s3" />);
    await flush();

    expect(screen.getByText(/Every complete file in this backup is already in your library/)).toBeTruthy();
    expect(
      (screen.getByRole('button', { name: /Restore missing files/ }) as HTMLButtonElement).disabled,
    ).toBe(true);
  });
});
