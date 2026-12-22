import React from 'react';
import { render, screen, fireEvent, waitFor } from '@testing-library/react';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { AlbumDetail } from '../AlbumDetail';
import { SmartAlbum } from '../../../types';

const fetchEventStory = vi.fn();
const generateEventStory = vi.fn();

vi.mock('../../../services/stories', () => ({
  fetchEventStory: (...args: unknown[]) => fetchEventStory(...args),
  generateEventStory: (...args: unknown[]) => generateEventStory(...args),
}));

vi.mock('../../PhotoGrid', () => ({
  PhotoGrid: () => <div data-testid="photo-grid" />,
}));

vi.mock('../../../hooks/useTelemetry', () => ({
  useTelemetry: () => ({ logAction: vi.fn() }),
}));

const eventAlbum: SmartAlbum = {
  id: 'smart-event-7',
  name: 'Lisbon',
  type: 'smart',
  smart_type: 'event-7',
  category: 'event',
  event_id: 7,
  photo_count: 12,
};

const renderDetail = (album: SmartAlbum) =>
  render(
    <AlbumDetail
      album={album}
      photos={[]}
      isLoading={false}
      onPhotoClick={vi.fn()}
      onBack={vi.fn()}
      selectedIds={new Set()}
      onToggleSelection={vi.fn()}
      onToggleGroupSelection={vi.fn()}
    />
  );

describe('AlbumDetail story recap', () => {
  beforeEach(() => {
    fetchEventStory.mockReset();
    generateEventStory.mockReset();
  });

  it('loads an existing story and hides the story panel when there is none', async () => {
    fetchEventStory.mockResolvedValueOnce(null);
    renderDetail(eventAlbum);
    await waitFor(() => expect(fetchEventStory).toHaveBeenCalledWith(7));
    expect(screen.queryByText('Story')).toBeNull();
    expect(screen.getByText('Generate story')).toBeTruthy();
  });

  it('generates a story and renders the result', async () => {
    fetchEventStory.mockResolvedValueOnce(null);
    generateEventStory.mockResolvedValueOnce({
      story: 'Four days of trams and pastries.',
      event_id: 7,
    });
    renderDetail(eventAlbum);

    fireEvent.click(screen.getByText('Generate story'));

    await waitFor(() => expect(generateEventStory).toHaveBeenCalledWith(7));
    expect(await screen.findByText('Four days of trams and pastries.')).toBeTruthy();
    expect(screen.getByText('Regenerate story')).toBeTruthy();
  });

  it('shows the missing-model message when generation fails', async () => {
    fetchEventStory.mockResolvedValueOnce(null);
    generateEventStory.mockRejectedValueOnce(
      new Error('Story needs a local LLM model. Download the Agent model in Settings → Models.')
    );
    renderDetail(eventAlbum);

    fireEvent.click(screen.getByText('Generate story'));

    expect(
      await screen.findByText(
        'Story needs a local LLM model. Download the Agent model in Settings → Models.'
      )
    ).toBeTruthy();
  });

  it('does not offer a story button on non-event albums', () => {
    renderDetail({
      id: 'smart-places',
      name: 'Places',
      type: 'smart',
      smart_type: 'places',
      photo_count: 3,
    });
    expect(screen.queryByText('Generate story')).toBeNull();
    expect(fetchEventStory).not.toHaveBeenCalled();
  });
});
