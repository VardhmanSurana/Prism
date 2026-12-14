import React from 'react';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, fireEvent } from '@testing-library/react';
import { ImageToolboxView } from '../ImageToolboxView';
import { StudioToolboxCatalog } from '../StudioToolboxCatalog';
import type { Photo } from '@/types';

vi.mock('../../PhotoView/PhotoBook', () => ({
  PhotoBook: ({ isOpen, initialPhotos }: { isOpen: boolean; initialPhotos: Photo[] }) =>
    isOpen ? <div data-testid="photobook-modal">{initialPhotos[0]?.filename}</div> : null,
}));

vi.mock('../../PhotoView/CollageMaker', () => ({
  CollageMaker: ({ isOpen, photos }: { isOpen: boolean; photos: Photo[] }) =>
    isOpen ? <div data-testid="collage-modal">{photos[0]?.filename}</div> : null,
}));

vi.mock('../../Editor/ImageEditor/EditingMode', () => ({
  EditingMode: () => null,
}));

describe('ImageToolboxView', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });

  it('uses sample photos by default in modals and catalog', () => {
    render(<ImageToolboxView photos={[]} />);

    fireEvent.click(screen.getByText('PDF Book'));
    expect(screen.getByTestId('photobook-modal').textContent).toBe('nature.png');
  });

  it('uses sample photos in Collage Maker by default', () => {
    render(<ImageToolboxView photos={[]} />);

    fireEvent.click(screen.getByText('Collage Maker'));
    expect(screen.getByTestId('collage-modal').textContent).toBe('nature.png');
  });

  it('forwards catalog converter quality when launching Format Converter', () => {
    vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:mock-converter-1');
    render(<ImageToolboxView />);

    const slider = screen.getByDisplayValue('85');
    fireEvent.change(slider, { target: { value: '70' } });
    fireEvent.click(screen.getByText('Open Converter'));

    expect(screen.getByText(/Back to Studio Toolbox/)).toBeTruthy();
    const fileInput = document.querySelector('input[type="file"]') as HTMLInputElement;
    fireEvent.change(fileInput, {
      target: { files: [new File(['abc'], 'photo.png', { type: 'image/png' })] },
    });
    expect(screen.getByDisplayValue('70')).toBeTruthy();
  });

  it('forwards Video Spotlight compression preset when launching Video Compressor', () => {
    const onLaunchTool = vi.fn();
    render(
      <StudioToolboxCatalog
        activeCategory="video"
        onCategoryChange={vi.fn()}
        onLaunchTool={onLaunchTool}
        onOpenPdf={vi.fn()}
        onOpenCollage={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByText('High'));
    fireEvent.click(screen.getByText('Configure Transcode Engine'));

    expect(onLaunchTool).toHaveBeenCalledWith('video-compress', 'video', {
      compressQuality: 'high',
    });
  });

  it('revokes uploaded blob URLs on unmount', () => {
    const revokeSpy = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {});
    const createSpy = vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:mock-image-1');

    const { unmount } = render(<ImageToolboxView />);
    fireEvent.click(screen.getByText('Open Converter'));

    const fileInput = document.querySelector('input[type="file"]') as HTMLInputElement;
    const file = new File(['abc'], 'test.png', { type: 'image/png' });
    fireEvent.change(fileInput, { target: { files: [file] } });

    expect(createSpy).toHaveBeenCalledTimes(1);
    unmount();
    expect(revokeSpy).toHaveBeenCalledWith('blob:mock-image-1');
  });
});
