import { render, screen, fireEvent } from '@testing-library/react';
import { describe, it, expect, vi } from 'vitest';
import React from 'react';
import { TransformPanel, ASPECT_RATIOS } from '../TransformPanel';
import { DEFAULT_ADJUSTMENTS } from '../filterEngine';

describe('TransformPanel aspect ratios', () => {
  it('includes 7:9 in ASPECT_RATIOS with value 7 / 9', () => {
    const ratio7x9 = ASPECT_RATIOS.find((r) => r.label === '7:9');
    expect(ratio7x9).toBeDefined();
    expect(ratio7x9?.value).toBeCloseTo(7 / 9, 5);
  });

  it('renders 7:9 ratio button and triggers handleSetAspectRatio when clicked', () => {
    const handleSetAspectRatio = vi.fn();
    const handleApplyCrop = vi.fn();
    const handleResetCrop = vi.fn();
    const handleRotate = vi.fn();
    const handleStraighten = vi.fn();
    const handleFlipH = vi.fn();
    const handleFlipV = vi.fn();
    const onAdjustmentsChange = vi.fn();

    render(
      <TransformPanel
        hasCropSelection={false}
        isImageCropped={false}
        handleApplyCrop={handleApplyCrop}
        handleResetCrop={handleResetCrop}
        currentRatio={NaN}
        handleSetAspectRatio={handleSetAspectRatio}
        handleRotate={handleRotate}
        straightenAngle={0}
        handleStraighten={handleStraighten}
        flipH={false}
        flipV={false}
        handleFlipH={handleFlipH}
        handleFlipV={handleFlipV}
        adjustments={DEFAULT_ADJUSTMENTS}
        onAdjustmentsChange={onAdjustmentsChange}
      />
    );

    const ratioButton = screen.getByRole('button', { name: '7:9' });
    expect(ratioButton).toBeDefined();
    expect(ratioButton.textContent).toContain('7:9');

    fireEvent.click(ratioButton);
    expect(handleSetAspectRatio).toHaveBeenCalledTimes(1);
    expect(handleSetAspectRatio).toHaveBeenCalledWith(7 / 9);
  });
});
