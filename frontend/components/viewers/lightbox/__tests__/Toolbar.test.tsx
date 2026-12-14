import React from 'react';
import { render, screen, fireEvent, waitFor } from '@testing-library/react';
import { describe, it, expect, vi } from 'vitest';
import { Toolbar } from '../Toolbar';
import { Photo } from '../../../../types';

const mockPhoto: Photo = {
  id: 1,
  uuid: 'photo-1',
  filename: 'IMG_0014.jpg',
  path: '/uploads/IMG_0014.jpg',
  url: '/api/v1/photos/1/thumbnail',
  width: 800,
  height: 600,
  date: '2026-01-01T10:00:00Z',
  isFavorite: false,
};

const renderToolbar = (onRename: (stem: string) => Promise<string | null>) =>
  render(
    <Toolbar
      photo={mockPhoto}
      highResStatus="loaded"
      showInfo={false}
      currentIndex={0}
      slideshowActive={false}
      canStartSlideshow={false}
      onClose={vi.fn()}
      onRename={onRename}
      onToggleShowInfo={vi.fn()}
      onToggleFavorite={vi.fn()}
    />,
  );

describe('Lightbox header filename rename', () => {
  it('edits only the stem inline, keeping the extension locked, and saves on Enter', async () => {
    const onRename = vi.fn().mockResolvedValue(null);
    renderToolbar(onRename);

    const input = screen.getByLabelText('File name') as HTMLInputElement;
    expect(input.value).toBe('IMG_0014');
    expect(screen.getByText('.jpg')).toBeTruthy();

    fireEvent.change(input, { target: { value: 'beach-day' } });
    fireEvent.submit(input.closest('form')!);

    await waitFor(() => expect(onRename).toHaveBeenCalledWith('beach-day'));
  });

  it('reverts on Escape without calling onRename', () => {
    const onRename = vi.fn().mockResolvedValue(null);
    renderToolbar(onRename);

    const input = screen.getByLabelText('File name') as HTMLInputElement;
    fireEvent.change(input, { target: { value: 'other' } });
    fireEvent.keyDown(input, { key: 'Escape' });

    expect(onRename).not.toHaveBeenCalled();
    expect(input.value).toBe('IMG_0014');
  });

  it('shows the server error and keeps the draft editable', async () => {
    const onRename = vi.fn().mockResolvedValue('A file with that name already exists on disk');
    renderToolbar(onRename);

    const input = screen.getByLabelText('File name') as HTMLInputElement;
    fireEvent.change(input, { target: { value: 'beach-day' } });
    fireEvent.submit(input.closest('form')!);

    expect(await screen.findByRole('alert')).toHaveProperty('textContent', 'A file with that name already exists on disk');
    expect(input.value).toBe('beach-day');
  });

  it('rejects an empty stem locally without calling onRename', () => {
    const onRename = vi.fn().mockResolvedValue(null);
    renderToolbar(onRename);

    const input = screen.getByLabelText('File name') as HTMLInputElement;
    fireEvent.change(input, { target: { value: '   ' } });
    fireEvent.submit(input.closest('form')!);

    expect(screen.getByRole('alert').textContent).toContain("can't be empty");
    expect(onRename).not.toHaveBeenCalled();
  });
});
