import React from 'react';
import { render, screen } from '@testing-library/react';
import { describe, it, expect, vi } from 'vitest';
import { AlbumDetail } from '../AlbumDetail';
import { SmartAlbum } from '../../../types';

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
      onShareAlbum={vi.fn()}
    />
  );

describe('AlbumDetail', () => {
  it('renders the album header and photo grid', () => {
    renderDetail(eventAlbum);
    expect(screen.getByText('Lisbon')).toBeTruthy();
    expect(screen.getByTestId('photo-grid')).toBeTruthy();
    expect(screen.getByText('Share')).toBeTruthy();
  });
});
