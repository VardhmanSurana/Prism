import React from 'react';
import { render, screen, fireEvent } from '@testing-library/react';
import { describe, it, expect, vi } from 'vitest';
import { MapTemporalSlider } from '../components/MapTemporalSlider';

describe('MapTemporalSlider Component', () => {
  const minTs = 1704067200000; // 2024-01-01
  const maxTs = 1735689600000; // 2024-12-31

  it('renders slider with photo counts and date range', () => {
    render(
      <MapTemporalSlider
        minTimestamp={minTs}
        maxTimestamp={maxTs}
        startTimestamp={minTs}
        endTimestamp={maxTs}
        filteredCount={42}
        totalCount={100}
        onStartChange={vi.fn()}
        onEndChange={vi.fn()}
        onReset={vi.fn()}
      />
    );

    expect(screen.getByText('Temporal Range Filter')).toBeTruthy();
    expect(screen.getByText('42')).toBeTruthy();
    expect(screen.getByText(/of 100 geotagged photos/)).toBeTruthy();
  });

  it('handles start slider drag with clamping and triggers onStartChange via transition', () => {
    const onStartChange = vi.fn();
    const midTs = minTs + (maxTs - minTs) / 2;

    render(
      <MapTemporalSlider
        minTimestamp={minTs}
        maxTimestamp={maxTs}
        startTimestamp={minTs}
        endTimestamp={maxTs}
        filteredCount={42}
        totalCount={100}
        onStartChange={onStartChange}
        onEndChange={vi.fn()}
        onReset={vi.fn()}
      />
    );

    const sliders = screen.getAllByRole('slider');
    const startSlider = sliders[0];

    fireEvent.change(startSlider, { target: { value: String(midTs) } });
    expect(onStartChange).toHaveBeenCalledWith(midTs);
  });

  it('handles end slider drag and triggers onEndChange', () => {
    const onEndChange = vi.fn();
    const midTs = minTs + (maxTs - minTs) / 2;

    render(
      <MapTemporalSlider
        minTimestamp={minTs}
        maxTimestamp={maxTs}
        startTimestamp={minTs}
        endTimestamp={maxTs}
        filteredCount={42}
        totalCount={100}
        onStartChange={vi.fn()}
        onEndChange={onEndChange}
        onReset={vi.fn()}
      />
    );

    const sliders = screen.getAllByRole('slider');
    const endSlider = sliders[1];

    fireEvent.change(endSlider, { target: { value: String(midTs) } });
    expect(onEndChange).toHaveBeenCalledWith(midTs);
  });

  it('enables reset button when filtered and handles click', () => {
    const onReset = vi.fn();
    const midTs = minTs + 1000;

    render(
      <MapTemporalSlider
        minTimestamp={minTs}
        maxTimestamp={maxTs}
        startTimestamp={midTs}
        endTimestamp={maxTs}
        filteredCount={20}
        totalCount={100}
        onStartChange={vi.fn()}
        onEndChange={vi.fn()}
        onReset={onReset}
      />
    );

    const resetBtn = screen.getByRole('button', { name: /Reset Range/i });
    expect(resetBtn.hasAttribute('disabled')).toBe(false);

    fireEvent.click(resetBtn);
    expect(onReset).toHaveBeenCalled();
  });
});
