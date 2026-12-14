import { describe, it, expect } from 'vitest';
import {
  formatBytes,
  formatTimecode,
  parseTimecode,
  estimateGifFrameCount,
  GIF_MAX_FRAMES,
} from '../videoTools';

describe('formatBytes', () => {
  it('formats zero and non-finite values as 0 B', () => {
    expect(formatBytes(0)).toBe('0 B');
    expect(formatBytes(-10)).toBe('0 B');
    expect(formatBytes(Number.NaN)).toBe('0 B');
  });

  it('formats bytes, kilobytes, megabytes, and gigabytes', () => {
    expect(formatBytes(512)).toBe('512 B');
    expect(formatBytes(1536)).toBe('1.5 KB');
    expect(formatBytes(2.4 * 1024 * 1024)).toBe('2.4 MB');
    expect(formatBytes(3 * 1024 * 1024 * 1024)).toBe('3.0 GB');
  });
});

describe('formatTimecode and parseTimecode', () => {
  it('formats seconds as HH:MM:SS.mmm', () => {
    expect(formatTimecode(0)).toBe('00:00:00.000');
    expect(formatTimecode(65.5)).toBe('00:01:05.500');
    expect(formatTimecode(3661.25)).toBe('01:01:01.250');
  });

  it('parses numeric, MM:SS, and HH:MM:SS.mmm strings', () => {
    expect(parseTimecode('12')).toBe(12);
    expect(parseTimecode('12.5')).toBe(12.5);
    expect(parseTimecode('1:02')).toBe(62);
    expect(parseTimecode('01:02:03.500')).toBeCloseTo(3723.5);
    expect(parseTimecode('01:02:03,25')).toBeCloseTo(3723.25);
  });

  it('rejects invalid timecodes', () => {
    expect(parseTimecode('')).toBeNull();
    expect(parseTimecode('1:60')).toBeNull();
    expect(parseTimecode('abc')).toBeNull();
  });
});

describe('estimateGifFrameCount', () => {
  it('computes frame counts and handles non-positive inputs', () => {
    expect(estimateGifFrameCount(0, 24)).toBe(0);
    expect(estimateGifFrameCount(5, 0)).toBe(0);
    expect(estimateGifFrameCount(2, 15)).toBe(30);
    expect(estimateGifFrameCount(1.1, 10)).toBe(11);
    expect(GIF_MAX_FRAMES).toBe(900);
  });
});
