import React from 'react';
import { describe, expect, it, vi, beforeEach } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';

const svc = vi.hoisted(() => ({
  fetchHiddenCount: vi.fn(),
  restoreHiddenMemories: vi.fn(),
  sendTestReminder: vi.fn(),
  setReminderFrequency: vi.fn(),
  getReminderPrefs: vi.fn(() => ({ frequency: 'off' })),
}));
vi.mock('@/services/memoryReminders', () => svc);

import { MemorySettings } from '../MemorySettings';

describe('MemorySettings', () => {
  beforeEach(() => vi.clearAllMocks());

  it('changes the reminder frequency', async () => {
    svc.fetchHiddenCount.mockResolvedValue(0);
    svc.setReminderFrequency.mockResolvedValue('saved');
    render(<MemorySettings />);
    fireEvent.click(screen.getByRole('radio', { name: /Weekly/ }));
    await waitFor(() => expect(screen.getByRole('radio', { name: /Weekly/ }).getAttribute('aria-checked')).toBe('true'));
    expect(svc.setReminderFrequency).toHaveBeenCalledWith('weekly');
  });

  it('explains when notifications are blocked and keeps the old choice', async () => {
    svc.fetchHiddenCount.mockResolvedValue(0);
    svc.setReminderFrequency.mockResolvedValue('blocked');
    render(<MemorySettings />);
    fireEvent.click(screen.getByRole('radio', { name: /Daily/ }));
    expect((await screen.findByRole('status')).textContent).toMatch(/blocked/);
    expect(screen.getByRole('radio', { name: /Off/ }).getAttribute('aria-checked')).toBe('true');
  });

  it('brings hidden memories back', async () => {
    svc.fetchHiddenCount.mockResolvedValue(2);
    svc.restoreHiddenMemories.mockResolvedValue(2);
    render(<MemorySettings />);
    expect(await screen.findByText(/hidden 2 memories/)).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: /Show hidden memories again/ }));
    expect((await screen.findByRole('status')).textContent).toBe('2 memories are back.');
    expect((screen.getByRole('button', { name: /Show hidden memories again/ }) as HTMLButtonElement).disabled).toBe(true);
  });
});
