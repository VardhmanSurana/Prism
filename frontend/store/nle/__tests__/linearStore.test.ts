import { describe, it, expect, beforeEach, vi } from 'vitest';
import { apiClient } from '@/services/apiClient';
import { pollProxyJob } from '@/services/videoProxy';
import { useNLEStore } from '@/store/nleStore';
import { migrateProjectJson } from '@/store/nle/projectStore';
import {
  clipsOverlap,
  computeLinearDuration,
  repackSpine,
} from '@/store/nle/timelineMath';
import {
  findAudioClip,
  findOverlayItem,
  findSelectedItem,
  findSpineClip,
} from '@/store/nle/helpers';
import {
  DEFAULT_EFFECTS,
  DEFAULT_TRANSFORM,
  type AudioClip,
  type OverlayItem,
  type SpineClip,
} from '@/types/nle';

vi.mock('@/services/videoProxy', () => ({
  pollProxyJob: vi.fn(() => () => {}),
}));

function makeSpineClip(overrides: Partial<SpineClip> = {}): SpineClip {
  return {
    id: overrides.id ?? 'clip_1',
    mediaType: 'video',
    sourceId: 1,
    sourcePath: '/media/sample.mp4',
    sourceDuration: 10,
    startFrame: 0,
    durationFrames: 120,
    inPoint: 0,
    outPoint: 4,
    speed: 1,
    fitMode: 'fit',
    volume: 1,
    muted: false,
    fadeIn: 0,
    fadeOut: 0,
    effects: { ...DEFAULT_EFFECTS },
    transform: { ...DEFAULT_TRANSFORM },
    ...overrides,
  };
}

function makeOverlay(overrides: Partial<OverlayItem> = {}): OverlayItem {
  return {
    id: overrides.id ?? 'overlay_1',
    kind: 'text',
    startFrame: 0,
    durationFrames: 60,
    text: 'Hello',
    fontSize: 36,
    fontFamily: 'Arial',
    fontColor: '#ffffff',
    x: 0,
    y: 0,
    scale: 1,
    rotation: 0,
    opacity: 1,
    ...overrides,
  };
}

function makeAudioClip(overrides: Partial<AudioClip> = {}): AudioClip {
  return {
    id: overrides.id ?? 'audio_1',
    sourceId: 2,
    sourcePath: '/media/music.mp3',
    sourceDuration: 20,
    startFrame: 0,
    durationFrames: 150,
    inPoint: 0,
    outPoint: 5,
    volume: 1,
    muted: false,
    fadeIn: 0,
    fadeOut: 0,
    ...overrides,
  };
}

function resetStore() {
  useNLEStore.setState({
    projectId: null,
    projectName: 'Untitled Edit',
    projectWidth: 1920,
    projectHeight: 1080,
    projectFps: 30,
    isDirty: false,
    isSaving: false,
    lastSavedAt: null,
    projectAssets: [],
    spine: [],
    overlays: [],
    audio: [],
    duration: 0,
    isPlaying: false,
    playheadPosition: 0,
    selectedItem: null,
    zoomLevel: 100,
    scrollOffset: 0,
    isExportDialogOpen: false,
    snapEnabled: true,
    bookmarks: [],
    clipboardItem: null,
    _past: [],
    _future: [],
  });
}

function assertGapless(spine: SpineClip[]) {
  let expectedStart = 0;
  for (const clip of spine) {
    expect(clip.startFrame).toBe(expectedStart);
    expect(clip.durationFrames).toBeGreaterThanOrEqual(1);
    expectedStart += clip.durationFrames;
  }
}

describe('Linear NLE Store & Timeline Math', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    resetStore();
  });

  it('repackSpine enforces gapless cumulative startFrames, clamps speed and transitions', () => {
    const c1 = makeSpineClip({
      id: 'a',
      startFrame: 999,
      inPoint: 0,
      outPoint: 2,
      speed: 1,
      transition: { type: 'crossfade', duration: 5 },
    });
    const c2 = makeSpineClip({
      id: 'b',
      startFrame: 12,
      inPoint: 0,
      outPoint: 4,
      speed: 8, // clamps to 4.0 -> 1s = 30 frames
    });
    const freeze = makeSpineClip({
      id: 'f',
      startFrame: 500,
      inPoint: 1,
      outPoint: 1,
      speed: 0,
      durationFrames: 60,
    });
    const c3 = makeSpineClip({
      id: 'c',
      startFrame: 0,
      inPoint: 0,
      outPoint: 2,
      speed: 0.1, // clamps to 0.25 -> 8s = 240 frames
    });

    const packed = repackSpine([c1, c2, freeze, c3], 30);
    assertGapless(packed);

    expect(packed[0].startFrame).toBe(0);
    expect(packed[0].durationFrames).toBe(60); // 2s * 30
    expect(packed[1].speed).toBe(4);
    expect(packed[1].durationFrames).toBe(30); // (4 / 4) * 30
    expect(packed[1].startFrame).toBe(60);
    // Transition on c1 clamped to 0.45 * min(2.0s, 1.0s) = 0.45s
    expect(packed[0].transition?.duration).toBeCloseTo(0.45, 5);

    expect(packed[2].speed).toBe(0);
    expect(packed[2].startFrame).toBe(90);
    expect(packed[2].durationFrames).toBe(60);

    expect(packed[3].speed).toBe(0.25);
    expect(packed[3].startFrame).toBe(150);
    expect(packed[3].durationFrames).toBe(240);
  });

  it('maintains gapless spine invariant across add, delete, reorder, speed change, and freeze frame', () => {
    const store = useNLEStore.getState();

    store.addSpineClip(makeSpineClip({ id: 'c1', inPoint: 0, outPoint: 3, durationFrames: 90 }));
    store.addSpineClip(makeSpineClip({ id: 'c2', inPoint: 0, outPoint: 2, durationFrames: 60 }));
    store.addSpineClip(makeSpineClip({ id: 'c3', inPoint: 0, outPoint: 4, durationFrames: 120 }), 1);

    let spine = useNLEStore.getState().spine;
    expect(spine.map((c) => c.id)).toEqual(['c1', 'c3', 'c2']);
    assertGapless(spine);
    expect(spine.map((c) => c.startFrame)).toEqual([0, 90, 210]);

    // Reorder c2 to index 0
    useNLEStore.getState().reorderSpineClip('c2', 0);
    spine = useNLEStore.getState().spine;
    expect(spine.map((c) => c.id)).toEqual(['c2', 'c1', 'c3']);
    assertGapless(spine);
    expect(spine.map((c) => c.startFrame)).toEqual([0, 60, 150]);

    // Speed change on c2 from 1x (60 frames) -> 2x (30 frames) ripples c1 & c3
    useNLEStore.getState().setSpineClipSpeed('c2', 2);
    spine = useNLEStore.getState().spine;
    assertGapless(spine);
    expect(spine[0].durationFrames).toBe(30);
    expect(spine[1].startFrame).toBe(30);
    expect(spine[2].startFrame).toBe(120);

    // Freeze frame inside c1 at t = 2.0s (frame 60 -> 30 frames into c1)
    useNLEStore.getState().addFreezeFrame('c1', 2.0);
    spine = useNLEStore.getState().spine;
    expect(spine.length).toBe(5);
    assertGapless(spine);
    expect(spine[1].durationFrames).toBe(30);
    expect(spine[2].speed).toBe(0);
    expect(spine[2].durationFrames).toBe(60); // 2s * 30fps
    expect(spine[3].durationFrames).toBe(60);
    expect(spine[4].startFrame).toBe(180);

    // Delete freeze frame ripples trailing clips back left
    const freezeId = spine[2].id;
    useNLEStore.getState().removeSpineClip(freezeId);
    spine = useNLEStore.getState().spine;
    expect(spine.length).toBe(4);
    assertGapless(spine);
    expect(spine[2].startFrame).toBe(60);
    expect(spine[3].startFrame).toBe(120);
  });

  it('splitSpineClip at 2x speed computes inPoint and outPoint accurately', () => {
    useNLEStore.getState().addSpineClip(
      makeSpineClip({
        id: 'fast',
        sourceDuration: 20,
        inPoint: 2,
        outPoint: 12,
        speed: 2,
        durationFrames: 150, // 5s timeline at 30fps
      }),
    );

    // Split at 2.5s timeline (frame 75) -> 2.5s * 2x = 5.0s source offset -> split at source 7.0s
    useNLEStore.getState().splitSpineClip('fast', 2.5);
    const spine = useNLEStore.getState().spine;
    expect(spine).toHaveLength(2);
    assertGapless(spine);

    expect(spine[0].inPoint).toBeCloseTo(2, 6);
    expect(spine[0].outPoint).toBeCloseTo(7, 6);
    expect(spine[0].durationFrames).toBe(75);

    expect(spine[1].inPoint).toBeCloseTo(7, 6);
    expect(spine[1].outPoint).toBeCloseTo(12, 6);
    expect(spine[1].startFrame).toBe(75);
    expect(spine[1].durationFrames).toBe(75);
  });

  it('trimSpineClip clamps deterministically within [0, sourceDuration] and 0.2s minimum span', () => {
    useNLEStore.getState().addSpineClip(
      makeSpineClip({
        id: 'trim_clip',
        sourceDuration: 10,
        inPoint: 2,
        outPoint: 8,
        speed: 1,
        durationFrames: 180,
      }),
    );

    useNLEStore.getState().trimSpineClip('trim_clip', 'in', -3);
    expect(useNLEStore.getState().spine[0].inPoint).toBe(0);

    useNLEStore.getState().trimSpineClip('trim_clip', 'out', 15);
    expect(useNLEStore.getState().spine[0].outPoint).toBe(10);

    useNLEStore.getState().trimSpineClip('trim_clip', 'in', 9.95);
    expect(useNLEStore.getState().spine[0].inPoint).toBeCloseTo(9.8, 6);
    expect(useNLEStore.getState().spine[0].durationFrames).toBe(6);

    useNLEStore.getState().trimSpineClip('trim_clip', 'out', 9.85);
    expect(useNLEStore.getState().spine[0].outPoint).toBeCloseTo(10, 6);
  });

  it('addMediaFromLibrary computes durationFrames using projectFps (30), never clip source fps (60)', async () => {
    vi.spyOn(apiClient, 'post').mockResolvedValueOnce({
      clip_id: 42,
      source_path: '/videos/60fps_clip.mp4',
      duration: 10,
      width: 1920,
      height: 1080,
      fps: 60,
      has_audio: true,
      proxy_status: 'queued',
      job_id: 'proxy-job-1',
    });

    const pollMock = vi.mocked(pollProxyJob);
    pollMock.mockImplementation((_jobId, onSettled) => {
      onSettled({ proxyPath: '/tmp/proxy_42.mp4' });
      return () => {};
    });

    await useNLEStore.getState().addMediaFromLibrary({
      id: 42,
      path: '/videos/60fps_clip.mp4',
      fps: 60,
    });

    const state = useNLEStore.getState();
    expect(state.spine).toHaveLength(1);
    expect(state.spine[0].durationFrames).toBe(300); // 10s * 30fps, NOT 600
    expect(state.spine[0].proxyPath).toBe('/tmp/proxy_42.mp4');
    expect(state.spine[0].mediaType).toBe('video');
    expect(state.duration).toBe(10);
  });

  it('addMediaFromLibrary routes images without analyze and audio files to audio[]', async () => {
    const postSpy = vi.spyOn(apiClient, 'post').mockResolvedValueOnce({
      clip_id: 77,
      source_path: '/audio/song.mp3',
      duration: 8,
      width: 0,
      height: 0,
      fps: 30,
      has_audio: true,
      proxy_status: 'not_needed',
    });

    await useNLEStore.getState().addMediaFromLibrary({
      id: 55,
      path: '/photos/sunset.jpg',
      duration: 4,
    });

    expect(postSpy).not.toHaveBeenCalled();
    expect(useNLEStore.getState().spine).toHaveLength(1);
    expect(useNLEStore.getState().spine[0].mediaType).toBe('image');
    expect(useNLEStore.getState().spine[0].durationFrames).toBe(120);

    await useNLEStore.getState().addMediaFromLibrary({
      id: 77,
      path: '/audio/song.mp3',
      filename: 'song.mp3',
    });

    expect(postSpy).toHaveBeenCalledTimes(1);
    expect(useNLEStore.getState().audio).toHaveLength(1);
    expect(useNLEStore.getState().audio[0].durationFrames).toBe(240);
  });

  it('undo() and redo() restore pre-edit and post-edit state accurately across multiple edits', () => {
    const store = useNLEStore.getState();

    // Edit 1: add c1
    store.addSpineClip(makeSpineClip({ id: 'c1', inPoint: 0, outPoint: 2, durationFrames: 60 }));
    // Edit 2: add c2
    useNLEStore.getState().addSpineClip(
      makeSpineClip({ id: 'c2', inPoint: 0, outPoint: 3, durationFrames: 90 }),
    );
    // Edit 3: add overlay
    useNLEStore.getState().addOverlayItem(makeOverlay({ id: 'o1', startFrame: 15, durationFrames: 45 }));

    expect(useNLEStore.getState().spine.map((c) => c.id)).toEqual(['c1', 'c2']);
    expect(useNLEStore.getState().overlays.map((o) => o.id)).toEqual(['o1']);
    expect(useNLEStore.getState().canUndo()).toBe(true);
    expect(useNLEStore.getState().canRedo()).toBe(false);

    // Undo Edit 3
    useNLEStore.getState().undo();
    expect(useNLEStore.getState().overlays).toHaveLength(0);
    expect(useNLEStore.getState().spine.map((c) => c.id)).toEqual(['c1', 'c2']);
    expect(useNLEStore.getState().canRedo()).toBe(true);

    // Undo Edit 2
    useNLEStore.getState().undo();
    expect(useNLEStore.getState().spine.map((c) => c.id)).toEqual(['c1']);
    expect(useNLEStore.getState().duration).toBe(2);

    // Redo Edit 2
    useNLEStore.getState().redo();
    expect(useNLEStore.getState().spine.map((c) => c.id)).toEqual(['c1', 'c2']);
    expect(useNLEStore.getState().duration).toBe(5);

    // Redo Edit 3
    useNLEStore.getState().redo();
    expect(useNLEStore.getState().overlays.map((o) => o.id)).toEqual(['o1']);
    expect(useNLEStore.getState().canRedo()).toBe(false);

    // New edit clears _future
    useNLEStore.getState().undo();
    expect(useNLEStore.getState().canRedo()).toBe(true);
    useNLEStore.getState().removeSpineClip('c2');
    expect(useNLEStore.getState().canRedo()).toBe(false);
    expect(useNLEStore.getState().spine.map((c) => c.id)).toEqual(['c1']);
  });

  it('saveProject sends width, height, fps, bookmarks, and schemaVersion: 2', async () => {
    const putSpy = vi.spyOn(apiClient, 'put').mockResolvedValueOnce({});

    useNLEStore.setState({
      projectId: 99,
      projectName: 'Summer Vlog',
      projectWidth: 3840,
      projectHeight: 2160,
      projectFps: 60,
      bookmarks: [{ id: 'bm_1', time: 1.5, label: 'Intro', color: '#3b82f6' }],
    });
    useNLEStore.getState().addSpineClip(
      makeSpineClip({ id: 'v1', inPoint: 0, outPoint: 2, durationFrames: 120 }),
    );

    await useNLEStore.getState().saveProject();

    expect(putSpy).toHaveBeenCalledTimes(1);
    const [url, body] = putSpy.mock.calls[0] as [string, Record<string, unknown>];
    expect(url).toBe('/api/v1/nle/projects/99');
    expect(body.name).toBe('Summer Vlog');
    expect(body.width).toBe(3840);
    expect(body.height).toBe(2160);
    expect(body.fps).toBe(60);

    const parsedJson = JSON.parse(String(body.project_json));
    expect(parsedJson.schemaVersion).toBe(2);
    expect(parsedJson.fps).toBe(60);
    expect(parsedJson.resolution).toEqual({ w: 3840, h: 2160 });
    expect(parsedJson.bookmarks).toHaveLength(1);
    expect(parsedJson.bookmarks[0].label).toBe('Intro');
    expect(parsedJson.spine).toHaveLength(1);
    expect(useNLEStore.getState().isDirty).toBe(false);
  });

  it('createProject sends an empty v2 LinearProjectState', async () => {
    const postSpy = vi.spyOn(apiClient, 'post').mockResolvedValueOnce({ id: 123 });

    const id = await useNLEStore.getState().createProject(10, '/media/a.mp4', 'My Edit');
    expect(id).toBe(123);
    expect(postSpy).toHaveBeenCalledTimes(1);

    const [, body] = postSpy.mock.calls[0] as [string, Record<string, unknown>];
    const parsed = JSON.parse(String(body.project_json));
    expect(parsed).toMatchObject({
      schemaVersion: 2,
      spine: [],
      overlays: [],
      audio: [],
      bookmarks: [],
    });
  });

  it('migrates v1 tracks (video -> spine, text/elements -> overlays, audio -> audio) cleanly', () => {
    const v1Json = {
      tracks: [
        {
          id: 'track-video',
          type: 'video',
          name: 'Video 1',
          muted: false,
          solo: false,
          visible: true,
          locked: false,
          clips: [
            {
              id: 'clip-2',
              sourceId: 2,
              sourcePath: '/media/photo.png',
              sourceDuration: 4,
              startFrame: 150,
              durationFrames: 120,
              inPoint: 0,
              outPoint: 4,
              speed: 1,
              volume: 1,
              muted: false,
              fadeIn: 0,
              fadeOut: 0,
              effects: { ...DEFAULT_EFFECTS },
              transform: { ...DEFAULT_TRANSFORM },
              keyframes: {},
            },
            {
              id: 'element-1',
              sourceId: 0,
              sourcePath: '',
              sourceDuration: 3,
              startFrame: 30,
              durationFrames: 90,
              inPoint: 0,
              outPoint: 3,
              speed: 1,
              volume: 0,
              muted: false,
              fadeIn: 0,
              fadeOut: 0,
              effects: { ...DEFAULT_EFFECTS },
              transform: { ...DEFAULT_TRANSFORM, rotation: 15 },
              keyframes: {},
              text: {
                text: '★',
                fontSize: 120,
                fontFamily: 'Arial',
                fontColor: '#eab308',
                x: 10,
                y: 20,
                start: 0,
                end: 3,
              },
            },
            {
              id: 'clip-1',
              sourceId: 1,
              sourcePath: '/media/intro.mp4',
              sourceDuration: 5,
              startFrame: 0,
              durationFrames: 150,
              inPoint: 0,
              outPoint: 5,
              speed: 1,
              volume: 1,
              muted: false,
              fadeIn: 0,
              fadeOut: 0,
              effects: { ...DEFAULT_EFFECTS },
              transform: { ...DEFAULT_TRANSFORM },
              keyframes: {},
            },
          ],
        },
        {
          id: 'track-text',
          type: 'text',
          name: 'Text 1',
          muted: false,
          solo: false,
          visible: true,
          locked: false,
          clips: [
            {
              id: 'txt-1',
              sourceId: 0,
              sourcePath: '',
              sourceDuration: 5,
              startFrame: 0,
              durationFrames: 150,
              inPoint: 0,
              outPoint: 5,
              speed: 1,
              volume: 0,
              muted: false,
              fadeIn: 0,
              fadeOut: 0,
              effects: { ...DEFAULT_EFFECTS },
              transform: { ...DEFAULT_TRANSFORM },
              keyframes: {},
              text: {
                text: 'Opening Title',
                fontSize: 72,
                fontFamily: 'Arial',
                fontColor: '#ffffff',
                x: 0,
                y: -40,
                start: 0,
                end: 5,
              },
            },
          ],
        },
        {
          id: 'track-audio',
          type: 'audio',
          name: 'Audio 1',
          muted: false,
          solo: false,
          visible: true,
          locked: false,
          clips: [
            {
              id: 'aud-1',
              sourceId: 9,
              sourcePath: '/media/bgm.mp3',
              sourceDuration: 30,
              startFrame: 0,
              durationFrames: 300,
              inPoint: 0,
              outPoint: 10,
              speed: 1,
              volume: 0.6,
              muted: false,
              fadeIn: 1,
              fadeOut: 1,
              effects: { ...DEFAULT_EFFECTS },
              transform: { ...DEFAULT_TRANSFORM },
              keyframes: {},
            },
          ],
        },
      ],
      bookmarks: [{ id: 'b1', time: 2, label: 'Beat', color: '#22c55e' }],
      zoomLevel: 150,
      scrollOffset: 40,
      projectAssets: [{ id: 1, path: '/media/intro.mp4', type: 'video' }],
    };

    const migrated = migrateProjectJson(v1Json, 30);
    expect(migrated.schemaVersion).toBe(2);

    // Video clips sorted by startFrame and magnetically packed
    expect(migrated.spine.map((c) => c.id)).toEqual(['clip-1', 'clip-2']);
    expect(migrated.spine[0].mediaType).toBe('video');
    expect(migrated.spine[0].fitMode).toBe('fit');
    expect(migrated.spine[0].startFrame).toBe(0);
    expect(migrated.spine[1].mediaType).toBe('image');
    expect(migrated.spine[1].startFrame).toBe(150);

    // Elements (sourcePath === '') and text track clips -> overlays
    expect(migrated.overlays.map((o) => o.id)).toEqual(['txt-1', 'element-1']);
    expect(migrated.overlays[0].text).toBe('Opening Title');
    expect(migrated.overlays[1].text).toBe('★');
    expect(migrated.overlays[1].rotation).toBe(15);

    // Audio track -> audio[]
    expect(migrated.audio).toHaveLength(1);
    expect(migrated.audio[0].id).toBe('aud-1');
    expect(migrated.audio[0].volume).toBe(0.6);

    // Metadata preserved
    expect(migrated.bookmarks).toHaveLength(1);
    expect(migrated.zoomLevel).toBe(150);
    expect(migrated.scrollOffset).toBe(40);
    expect(migrated.projectAssets).toHaveLength(1);
    expect(migrated.duration).toBe(10); // audio ends at 300 frames / 30fps = 10s
  });

  it('migrates Explore highlight formats (both top-level clips and legacy highlight tracks)', () => {
    const exploreTopLevel = {
      clips: [
        {
          id: 'hl-2',
          photoId: 12,
          path: '/photos/beach.jpg',
          type: 'image',
          startTime: 3.5,
          duration: 4,
          sourceStart: 0,
          sourceDuration: 4,
        },
        {
          id: 'hl-1',
          photoId: 11,
          path: '/photos/sunrise.mp4',
          type: 'video',
          startTime: 0,
          duration: 4,
          sourceStart: 0,
          sourceDuration: 4,
        },
      ],
    };

    const migrated = migrateProjectJson(exploreTopLevel, 30);
    expect(migrated.schemaVersion).toBe(2);
    expect(migrated.spine.map((c) => c.id)).toEqual(['hl-1', 'hl-2']);
    expect(migrated.spine[0].mediaType).toBe('video');
    expect(migrated.spine[1].mediaType).toBe('image');
    assertGapless(migrated.spine);

    const legacyExploreTracks = {
      tracks: [
        {
          id: 'track-video-main',
          type: 'video',
          clips: exploreTopLevel.clips,
        },
      ],
    };
    const migratedLegacy = migrateProjectJson(legacyExploreTracks, 30);
    expect(migratedLegacy.spine.map((c) => c.id)).toEqual(['hl-1', 'hl-2']);
    assertGapless(migratedLegacy.spine);
  });

  it('supports detachAudio, subtitles, overlays, audio lane actions, keyer, and selection helpers', async () => {
    const store = useNLEStore.getState();
    store.addSpineClip(
      makeSpineClip({ id: 'sp1', inPoint: 0, outPoint: 3, durationFrames: 90, volume: 0.8 }),
    );

    // Detach audio
    useNLEStore.getState().detachAudio('sp1');
    let s = useNLEStore.getState();
    expect(s.spine[0].muted).toBe(true);
    expect(s.audio).toHaveLength(1);
    expect(s.audio[0].startFrame).toBe(0);
    expect(s.audio[0].volume).toBe(0.8);

    // Selection helpers
    s.selectItem({ lane: 'spine', id: 'sp1' });
    expect(useNLEStore.getState().getSelectedSpineClip()?.id).toBe('sp1');
    expect(useNLEStore.getState().getSelectedAudioClip()).toBeNull();

    const audioId = useNLEStore.getState().audio[0].id;
    useNLEStore.getState().selectItem({ lane: 'audio', id: audioId });
    expect(useNLEStore.getState().getSelectedAudioClip()?.id).toBe(audioId);
    expect(findAudioClip(useNLEStore.getState().audio, audioId)?.id).toBe(audioId);
    expect(
      findSelectedItem(useNLEStore.getState(), { lane: 'audio', id: audioId })?.id,
    ).toBe(audioId);

    // Audio move & trim
    useNLEStore.getState().moveAudioClip(audioId, 30);
    expect(useNLEStore.getState().audio[0].startFrame).toBe(30);
    useNLEStore.getState().trimAudioClip(audioId, 'out', 30, 60, 0, 2);
    expect(useNLEStore.getState().audio[0].durationFrames).toBe(60);
    expect(useNLEStore.getState().audio[0].outPoint).toBe(2);

    // Subtitles
    vi.spyOn(apiClient, 'post').mockResolvedValueOnce({
      subtitles: [{ start: 1, end: 2.5, text: 'Hello world' }],
    });
    await useNLEStore.getState().generateSubtitles('/media/sample.mp4', 1);
    s = useNLEStore.getState();
    expect(s.overlays).toHaveLength(1);
    expect(s.overlays[0].kind).toBe('text');
    expect(s.overlays[0].text).toBe('Hello world');
    expect(s.overlays[0].startFrame).toBe(30);
    expect(s.overlays[0].durationFrames).toBe(45);

    const overlayId = s.overlays[0].id;
    s.selectItem({ lane: 'overlays', id: overlayId });
    expect(useNLEStore.getState().getSelectedOverlay()?.id).toBe(overlayId);
    expect(findOverlayItem(useNLEStore.getState().overlays, overlayId)?.text).toBe('Hello world');
    expect(findSpineClip(useNLEStore.getState().spine, 'sp1')?.id).toBe('sp1');

    // Overlay trim
    useNLEStore.getState().trimOverlayItem(overlayId, 'in', 45);
    expect(useNLEStore.getState().overlays[0].startFrame).toBe(45);
    expect(useNLEStore.getState().overlays[0].durationFrames).toBe(30);

    // Keyer & background
    useNLEStore.getState().setClipKeyer('sp1', {
      enabled: true,
      mattePath: '/tmp/matte.mp4',
      hasAudio: true,
      screenColor: 'green',
      despill: 0.8,
      despeckle: true,
      generatedAt: '2026-01-01T00:00:00Z',
      sourceHash: 'abc',
    });
    useNLEStore.getState().setClipKeyerBackground('sp1', {
      type: 'color',
      color: '#112233',
    });
    expect(useNLEStore.getState().spine[0].keyer?.background?.color).toBe('#112233');
    useNLEStore.getState().setClipKeyerEnabled('sp1', false);
    expect(useNLEStore.getState().spine[0].keyer?.enabled).toBe(false);

    // Pure helpers
    expect(
      clipsOverlap(
        { startFrame: 0, durationFrames: 30 },
        { startFrame: 29, durationFrames: 30 },
      ),
    ).toBe(true);
    expect(
      clipsOverlap(
        { startFrame: 0, durationFrames: 30 },
        { startFrame: 30, durationFrames: 30 },
      ),
    ).toBe(false);
    expect(computeLinearDuration(useNLEStore.getState().spine, [], [], 30)).toBe(3);
  });
});
