import React from 'react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, screen, fireEvent, act } from '@testing-library/react';
import { CollageMaker } from '../CollageMaker';
import { SAMPLE_TOOLBOX_PHOTOS } from '../../ImageToolbox/sampleImages';

describe('CollageMaker', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('uses sample images by default and renders 15 custom collage templates', () => {
    render(<CollageMaker photos={[]} isOpen={true} onClose={vi.fn()} />);

    expect(screen.getByText(`${SAMPLE_TOOLBOX_PHOTOS.length} photos`)).toBeTruthy();
    expect(screen.getByText('Layout Templates (15)')).toBeTruthy();
    expect(screen.getByText('Bento Quartet')).toBeTruthy();
    expect(screen.getByText('Center Focus')).toBeTruthy();
    expect(screen.getByText('9-Grid Contact')).toBeTruthy();
  });

  it('imports images from the file browser and revokes blob URLs on unmount', () => {
    const revokeSpy = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {});
    vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:imported-1');

    const { unmount } = render(<CollageMaker photos={[]} isOpen={true} onClose={vi.fn()} />);

    const fileInput = document.querySelector('input[type="file"]') as HTMLInputElement;
    const file = new File(['img'], 'custom-photo.png', { type: 'image/png' });
    fireEvent.change(fileInput, { target: { files: [file] } });

    expect(screen.getByText(`${SAMPLE_TOOLBOX_PHOTOS.length + 1} photos`)).toBeTruthy();

    unmount();
    expect(revokeSpy).toHaveBeenCalledWith('blob:imported-1');
  });

  it('supports zooming, panning, and rotating a slot', () => {
    render(<CollageMaker photos={[]} isOpen={true} onClose={vi.fn()} />);

    const slot0 = screen.getByTestId('collage-slot-0');

    // Zoom via button
    fireEvent.click(screen.getByTitle('Zoom in'));
    expect(screen.getByText('1.2×')).toBeTruthy();

    // Pan by dragging inside slot 0
    fireEvent.mouseDown(slot0, { button: 0, clientX: 50, clientY: 50 });
    fireEvent.mouseMove(slot0, { clientX: 90, clientY: 70 });
    fireEvent.mouseUp(slot0);

    // Rotate slot 1
    fireEvent.click(screen.getByTitle('Rotate slot 1 90°'));

    // Reset fit returns zoom to 1.0×
    fireEvent.click(screen.getByText('Reset Fit'));
    expect(screen.getByText('1.0×')).toBeTruthy();
  });

  it('supports long-click to select a slot and click another slot to swap them', () => {
    vi.useFakeTimers();
    vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:dropped-1');

    render(<CollageMaker photos={[]} isOpen={true} onClose={vi.fn()} />);

    const slot0 = screen.getByTestId('collage-slot-0');
    const slot1 = screen.getByTestId('collage-slot-1');

    // Drop a file onto slot 0
    const file = new File(['img'], 'dropped.png', { type: 'image/png' });
    fireEvent.drop(slot0, {
      dataTransfer: { files: [file], types: ['Files'] },
    });
    expect(screen.getByText(`${SAMPLE_TOOLBOX_PHOTOS.length + 1} photos`)).toBeTruthy();

    // Long-click slot 0 (hold 400ms) to enter swap mode
    fireEvent.mouseDown(slot0, { button: 0, clientX: 20, clientY: 20 });
    act(() => {
      vi.advanceTimersByTime(400);
    });
    fireEvent.mouseUp(slot0);

    expect(screen.getByText('Swap Source')).toBeTruthy();

    // Click slot 1 to complete the swap
    fireEvent.click(slot1);
    expect(screen.queryByText('Swap Source')).toBeNull();
  });
});
