import { describe, it, expect } from 'vitest';
import {
  computeStraightenScale,
  isQuarterTurn,
  rotateNormalizedRect,
  rotatedDimensions,
} from '../utils/transformUtils';

describe('transformUtils', () => {
  it('straighten scale covers the frame without recursing', () => {
    expect(computeStraightenScale(0, 400, 300)).toBe(1);
    expect(computeStraightenScale(45, 100, 100)).toBeCloseTo(Math.SQRT2, 5);
    // Worst axis wins for a non-square frame.
    expect(computeStraightenScale(45, 200, 100)).toBeCloseTo(
      Math.cos(Math.PI / 4) + 2 * Math.sin(Math.PI / 4),
      5,
    );
  });

  it('reports swapped dimensions for quarter turns only', () => {
    expect(rotatedDimensions(400, 300, 0)).toEqual({ width: 400, height: 300 });
    expect(rotatedDimensions(400, 300, 90)).toEqual({ width: 300, height: 400 });
    expect(rotatedDimensions(400, 300, 180)).toEqual({ width: 400, height: 300 });
    expect(rotatedDimensions(400, 300, 270)).toEqual({ width: 300, height: 400 });
    expect(rotatedDimensions(400, 300, -90)).toEqual({ width: 300, height: 400 });
    expect(isQuarterTurn(90)).toBe(true);
    expect(isQuarterTurn(180)).toBe(false);
    expect(isQuarterTurn(-90)).toBe(true);
  });

  it('rotates a selection with the image', () => {
    const rect = { x: 0.1, y: 0.2, width: 0.3, height: 0.4 };
    const close = (actual: { x: number; y: number; width: number; height: number }, expected: typeof rect) => {
      expect(actual.x).toBeCloseTo(expected.x, 6);
      expect(actual.y).toBeCloseTo(expected.y, 6);
      expect(actual.width).toBeCloseTo(expected.width, 6);
      expect(actual.height).toBeCloseTo(expected.height, 6);
    };
    expect(rotateNormalizedRect(rect, 0)).toEqual(rect);
    close(rotateNormalizedRect(rect, 90), { x: 0.4, y: 0.1, width: 0.4, height: 0.3 });
    close(rotateNormalizedRect(rotateNormalizedRect(rect, 90), 270), rect);
    close(rotateNormalizedRect({ x: 0, y: 0, width: 1, height: 1 }, 90), {
      x: 0,
      y: 0,
      width: 1,
      height: 1,
    });
  });
});
