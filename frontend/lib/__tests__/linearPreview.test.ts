import { describe, expect, it, vi } from 'vitest';
import {
  audioSourceTime,
  clipMediaPath,
  getActiveAudioClips,
  getActiveOverlays,
  getActiveSpineClip,
  getTransitionAtPlayhead,
  mediaTimeForSpineClip,
  drawOverlayItem,
  spineSourceTime,
  stickerSizePx,
} from '../linearPreview';
import { computeFitScale, sourceAspectOf } from '../videoShaderMapper';
import type { AudioClip, OverlayItem, SpineClip } from '@/types/nle';

function spineClip(overrides: Partial<SpineClip>): SpineClip {
  return {
    id: 'c1',
    mediaType: 'video',
    sourceId: 1,
    sourcePath: '/media/a.mp4',
    sourceDuration: 10,
    startFrame: 0,
    durationFrames: 90,
    inPoint: 0,
    outPoint: 3,
    speed: 1,
    fitMode: 'fit',
    volume: 1,
    muted: false,
    fadeIn: 0,
    fadeOut: 0,
    effects: {
      brightness: 0,
      contrast: 0,
      saturation: 0,
      temperature: 0,
      highlights: 0,
      shadows: 0,
      sharpness: 0,
      vignette: 0,
      noiseReduction: 0,
    },
    transform: { x: 0, y: 0, scaleX: 1, scaleY: 1, rotation: 0, opacity: 1 },
    ...overrides,
  };
}

describe('getActiveSpineClip', () => {
  it('returns the clip covering the playhead frame', () => {
    const spine = [
      spineClip({ id: 'a', startFrame: 0, durationFrames: 90 }),
      spineClip({ id: 'b', startFrame: 90, durationFrames: 60 }),
    ];
    expect(getActiveSpineClip(spine, 0, 30)?.id).toBe('a');
    expect(getActiveSpineClip(spine, 2.9, 30)?.id).toBe('a');
    expect(getActiveSpineClip(spine, 3.0, 30)?.id).toBe('b');
  });

  it('returns null past the end (no previous-clip hold)', () => {
    const spine = [spineClip({ startFrame: 0, durationFrames: 30 })];
    expect(getActiveSpineClip(spine, 1.0, 30)).toBeNull();
    expect(getActiveSpineClip(spine, 5, 30)).toBeNull();
  });
});

describe('getTransitionAtPlayhead', () => {
  it('activates only in the outgoing clip tail window', () => {
    const spine = [
      spineClip({
        id: 'a',
        startFrame: 0,
        durationFrames: 90,
        transition: { type: 'crossfade', duration: 0.5 },
      }),
      spineClip({ id: 'b', startFrame: 90, durationFrames: 90 }),
    ];
    expect(getTransitionAtPlayhead(spine, 2.0, 30)).toBeNull();
    const active = getTransitionAtPlayhead(spine, 2.9, 30);
    expect(active?.clip.id).toBe('a');
    expect(active?.nextClip.id).toBe('b');
    expect(active?.type).toBe('crossfade');
    expect(active?.progress).toBeGreaterThanOrEqual(0.8);
    expect(getTransitionAtPlayhead(spine, 3.0, 30)).toBeNull();
  });
});

describe('source time math', () => {
  it('applies speed and inPoint linearly', () => {
    const clip = spineClip({ startFrame: 60, inPoint: 2, outPoint: 8, speed: 2 });
    // playhead 3s = 1s into clip at 2x -> source 4s
    expect(spineSourceTime(clip, 3, 30)).toBe(4);
    expect(mediaTimeForSpineClip(clip, 3, 30)).toBe(4);
  });

  it('freeze frames stay at inPoint', () => {
    const clip = spineClip({ startFrame: 0, inPoint: 1.5, speed: 0 });
    expect(spineSourceTime(clip, 2, 30)).toBe(1.5);
  });

  it('keyed media time excludes inPoint', () => {
    const clip = spineClip({
      startFrame: 0,
      inPoint: 2,
      speed: 1,
      keyer: {
        enabled: true,
        mattePath: '/tmp/matte.mp4',
        foregroundPath: '/tmp/fg.mp4',
        hasAudio: true,
        screenColor: 'auto',
        despill: 1,
        despeckle: true,
        generatedAt: '2026-01-01T00:00:00Z',
        sourceHash: 'x',
      },
    });
    // 1s into clip -> source 3s, keyed media time 1s
    expect(mediaTimeForSpineClip(clip, 1, 30)).toBe(1);
    expect(clipMediaPath(clip)).toBe('/tmp/fg.mp4');
  });

  it('audio source time offsets by inPoint', () => {
    const clip: AudioClip = {
      id: 'a1',
      sourceId: 1,
      sourcePath: '/m.mp3',
      sourceDuration: 60,
      startFrame: 30,
      durationFrames: 180,
      inPoint: 5,
      outPoint: 11,
      volume: 1,
      muted: false,
      fadeIn: 0,
      fadeOut: 0,
    };
    expect(audioSourceTime(clip, 3, 30)).toBe(7);
  });
});

describe('lane filters', () => {
  it('overlays and audio include only covering items', () => {
    const overlays: OverlayItem[] = [
      {
        id: 'o1',
        kind: 'text',
        startFrame: 30,
        durationFrames: 30,
        text: 'hi',
        fontSize: 36,
        fontFamily: 'Arial',
        fontColor: '#fff',
        x: 0,
        y: 0,
        scale: 1,
        rotation: 0,
        opacity: 1,
      },
    ];
    expect(getActiveOverlays(overlays, 1.5, 30)).toHaveLength(1);
    expect(getActiveOverlays(overlays, 0.5, 30)).toHaveLength(0);

    const audio: AudioClip[] = [
      {
        id: 'a1',
        sourceId: 1,
        sourcePath: '/m.mp3',
        sourceDuration: 60,
        startFrame: 0,
        durationFrames: 90,
        inPoint: 0,
        outPoint: 3,
        volume: 1,
        muted: false,
        fadeIn: 0,
        fadeOut: 0,
      },
    ];
    expect(getActiveAudioClips(audio, 1, 30)).toHaveLength(1);
    expect(getActiveAudioClips(audio, 4, 30)).toHaveLength(0);
  });
});

describe('stickerSizePx', () => {
  it('matches backend sizing', () => {
    const base: OverlayItem = {
      id: 'o1',
      kind: 'sticker',
      stickerId: 'star',
      startFrame: 0,
      durationFrames: 30,
      text: '',
      fontSize: 80,
      fontFamily: 'Arial',
      fontColor: '#fff',
      x: 0,
      y: 0,
      scale: 1,
      rotation: 0,
      opacity: 1,
    };
    expect(stickerSizePx(base)).toBeCloseTo(108);
    expect(stickerSizePx({ ...base, fontSize: 10 })).toBe(140);
    expect(stickerSizePx({ ...base, scale: 2 })).toBeCloseTo(216);
  });
});

describe('computeFitScale', () => {
  it('fits portrait into landscape with pillarbox', () => {
    const s = computeFitScale(9 / 16, 1920, 1080, 'fit');
    expect(s.x).toBeCloseTo(0.3164, 3);
    expect(s.y).toBe(1);
  });

  it('fills portrait into landscape by cropping vertically', () => {
    const s = computeFitScale(9 / 16, 1920, 1080, 'fill');
    expect(s.y).toBeCloseTo(3.1605, 3);
    expect(s.x).toBe(1);
  });

  it('fits wide source with letterbox', () => {
    const s = computeFitScale(2.33, 1920, 1080, 'fit');
    expect(s.y).toBeLessThan(1);
    expect(s.x).toBe(1);
  });

  it('unknown aspect is unit scale', () => {
    expect(computeFitScale(undefined, 1920, 1080, 'fit')).toEqual({ x: 1, y: 1 });
  });
});

describe('sourceAspectOf', () => {
  it('reads canvas dimensions', () => {
    const canvas = document.createElement('canvas');
    canvas.width = 640;
    canvas.height = 480;
    expect(sourceAspectOf(canvas)).toBeCloseTo(4 / 3);
  });
});

describe('drawOverlayItem smoke', () => {
  it('draws text and sticker via ctx calls', () => {
    const calls: string[] = [];
    const ctx = {
      save: vi.fn(),
      restore: vi.fn(),
      translate: vi.fn(),
      rotate: vi.fn(),
      beginPath: vi.fn(() => calls.push('begin')),
      roundRect: vi.fn(),
      arc: vi.fn(),
      moveTo: vi.fn(),
      lineTo: vi.fn(),
      closePath: vi.fn(),
      bezierCurveTo: vi.fn(),
      fill: vi.fn(() => calls.push('fill')),
      fillText: vi.fn(() => calls.push('fillText')),
      measureText: vi.fn(() => ({ width: 50 })),
      fillStyle: '',
      globalAlpha: 1,
      font: '',
      textAlign: '',
      textBaseline: '',
    } as unknown as CanvasRenderingContext2D;

    drawOverlayItem(
      ctx,
      {
        id: 'o1',
        kind: 'text',
        startFrame: 0,
        durationFrames: 30,
        text: 'Hello',
        fontSize: 48,
        fontFamily: 'Arial',
        fontColor: '#ffffff',
        x: 0,
        y: 0,
        scale: 1,
        rotation: 0,
        opacity: 1,
      },
      1920,
      1080,
    );
    expect(calls).toContain('fillText');
  });
});
