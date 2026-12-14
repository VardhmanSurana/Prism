import { useEffect, useRef } from 'react';
import type { AudioClip, ClipAudioEQ, SpineClip } from '@/types/nle';
import { DEFAULT_AUDIO_EQ } from '@/types/nle';
import { useAudioContext } from '@/hooks/useAudioContext';
import { getActiveSpineClip } from '@/lib/linearPreview';

interface AudioNodeEntry {
  source: MediaElementAudioSourceNode;
  lowFilter: BiquadFilterNode;
  midFilter: BiquadFilterNode;
  highFilter: BiquadFilterNode;
  gainNode: GainNode;
}

/** Linear-lane clip shape shared by spine and audio lane entries. */
interface MixerClip {
  id: string;
  startFrame: number;
  durationFrames: number;
  volume: number;
  muted: boolean;
  fadeIn: number;
  fadeOut: number;
  eq?: ClipAudioEQ;
  speed?: number;
}

/**
 * useAudioMixer - Drives WebAudio (3-band EQ, volume, fades, ducking) for
 * live preview media elements in the linear model. Elements are registered
 * by the caller in a live Map (spine video/image-media + audio-lane
 * <audio> elements); this hook never plays/pauses/seeks them.
 *
 * Ducking: audio-lane clips with `eq.ducking` drop to 25% while an
 * unmuted spine video clip is under the playhead.
 */
export function useAudioMixer(
  elements: Map<string, HTMLMediaElement | null>,
  spine: SpineClip[],
  audio: AudioClip[],
  isPlaying: boolean,
  playheadPosition: number,
  projectFps: number,
) {
  const { getOrCreateContext, resume } = useAudioContext();
  const nodesRef = useRef<Map<HTMLMediaElement, AudioNodeEntry>>(new Map());
  const lastRunRef = useRef(0);

  useEffect(() => {
    if (isPlaying) resume();
  }, [isPlaying, resume]);

  useEffect(() => {
    const now = performance.now();
    if (now - lastRunRef.current < 100 && isPlaying) return;
    lastRunRef.current = now;

    const { ctx, masterGain } = getOrCreateContext();
    if (!ctx || !masterGain) return;

    const activeSpine = getActiveSpineClip(spine, playheadPosition, projectFps);
    const speechIsActive = !!(
      activeSpine &&
      activeSpine.mediaType === 'video' &&
      activeSpine.speed !== 0 &&
      !activeSpine.muted &&
      activeSpine.volume > 0
    );

    const seenElements = new Set<HTMLMediaElement>();

    const driveClip = (clip: MixerClip, isAudioLane: boolean) => {
      const el = elements.get(clip.id);
      if (!el) return;
      seenElements.add(el);

      let entry = nodesRef.current.get(el);
      if (!entry) {
        try {
          const source = ctx.createMediaElementSource(el);
          const lowFilter = ctx.createBiquadFilter();
          lowFilter.type = 'lowshelf';
          lowFilter.frequency.value = 320;
          const midFilter = ctx.createBiquadFilter();
          midFilter.type = 'peaking';
          midFilter.frequency.value = 1000;
          midFilter.Q.value = 1.0;
          const highFilter = ctx.createBiquadFilter();
          highFilter.type = 'highshelf';
          highFilter.frequency.value = 3200;
          const gainNode = ctx.createGain();
          source.connect(lowFilter);
          lowFilter.connect(midFilter);
          midFilter.connect(highFilter);
          highFilter.connect(gainNode);
          gainNode.connect(masterGain);
          entry = { source, lowFilter, midFilter, highFilter, gainNode };
          nodesRef.current.set(el, entry);
        } catch {
          // createMediaElementSource throws if the element was already
          // claimed by another context; leave that element unmixed.
          return;
        }
      }

      // Constant spine speed (no keyframes in the linear model).
      if (!isAudioLane && clip.speed !== undefined && clip.speed > 0 && isPlaying) {
        if (Math.abs(el.playbackRate - clip.speed) > 0.05) {
          el.playbackRate = clip.speed;
        }
      }

      const eq = clip.eq ?? DEFAULT_AUDIO_EQ;
      entry.lowFilter.gain.setValueAtTime(eq.lowGain, ctx.currentTime);
      entry.midFilter.gain.setValueAtTime(eq.midGain, ctx.currentTime);
      entry.highFilter.gain.setValueAtTime(eq.highGain, ctx.currentTime);

      const relativeTime = playheadPosition - clip.startFrame / projectFps;
      const clipDurationSec = clip.durationFrames / projectFps;

      let fadeMult = 1.0;
      if (clip.fadeIn > 0 && relativeTime < clip.fadeIn) {
        fadeMult *= Math.max(0, relativeTime / clip.fadeIn);
      }
      if (clip.fadeOut > 0 && relativeTime > clipDurationSec - clip.fadeOut) {
        const rem = clipDurationSec - relativeTime;
        fadeMult *= Math.max(0, rem / clip.fadeOut);
      }

      let duckingMult = 1.0;
      if (isAudioLane && eq.ducking && speechIsActive) {
        duckingMult = 0.25;
      }

      const baseVolume = clip.muted ? 0 : clip.volume;
      const clampedVolume = Math.max(0, Math.min(1, baseVolume));
      entry.gainNode.gain.setValueAtTime(clampedVolume * fadeMult * duckingMult, ctx.currentTime);
    };

    for (const clip of spine) driveClip(clip, false);
    for (const clip of audio) driveClip(clip, true);

    for (const [el, entry] of nodesRef.current) {
      if (!seenElements.has(el)) {
        entry.source.disconnect();
        entry.lowFilter.disconnect();
        entry.midFilter.disconnect();
        entry.highFilter.disconnect();
        entry.gainNode.disconnect();
        nodesRef.current.delete(el);
      }
    }
  }, [elements, spine, audio, playheadPosition, projectFps, isPlaying, getOrCreateContext]);

  useEffect(() => {
    return () => {
      for (const [, entry] of nodesRef.current) {
        entry.source.disconnect();
        entry.lowFilter.disconnect();
        entry.midFilter.disconnect();
        entry.highFilter.disconnect();
        entry.gainNode.disconnect();
      }
      nodesRef.current.clear();
    };
  }, []);
}
