import { useState, useEffect, useMemo } from 'react';
import { Photo } from '../types';
import { resolveUrl } from '../constants';

interface UseImageHighResProps {
  photo: Photo;
}

/**
 * useImageHighRes - Progressive loader: displays the cached 2048px thumbnail
 * as soon as it arrives (near-instant, disk-cached server-side), then swaps
 * to the full-resolution original once it has fully downloaded and decoded.
 * Without the mid-tier the viewer waits for the entire original file before
 * showing anything sharp.
 */
export const useImageHighRes = ({ photo }: UseImageHighResProps) => {
  const [highResStatus, setHighResStatus] = useState<'loading' | 'loaded' | 'error'>('loading');
  const [currentHighResUrl, setCurrentHighResUrl] = useState<string | null>(null);

  /**
   * highResUrl - Final full-resolution URL (used for editing/copying).
   * For HEIC it is also the display target — browsers can't decode HEIC.
   */
  const highResUrl = useMemo(() => {
    const isHeic =
      photo.path?.toLowerCase().endsWith('.heic') ||
      photo.filename?.toLowerCase().endsWith('.heic');

    if (isHeic) {
      const key = photo.uuid || photo.id;
      return resolveUrl(`/api/v1/photos/${key}/thumbnail?size=2048&h=${photo.hash}`);
    }

    const url = photo.path
      ? `local://${photo.path}`
      : photo.url || '';

    const sep = url.includes('?') ? '&' : '?';
    const buster = photo.hash ? `${sep}h=${photo.hash}` : '';

    return resolveUrl(`${url}${buster}`);
  }, [photo.url, photo.path, photo.filename, photo.id, photo.hash]);

  /**
   * midResUrl - Screen-resolution thumbnail shown while the original streams.
   */
  const midResUrl = useMemo(() => {
    const key = photo.uuid || photo.id;
    const buster = photo.hash ? `&h=${photo.hash}` : '';
    return resolveUrl(`/api/v1/photos/${key}/thumbnail?size=2048${buster}`);
  }, [photo.uuid, photo.id, photo.hash]);

  useEffect(() => {
    const VIDEO_EXTENSIONS = ['.mp4', '.mov', '.mkv', '.webm', '.avi', '.m4v', '.flv', '.wmv', '.3gp', '.ts', '.m2ts'];
    const isVideo =
      photo.type === 'video' ||
      photo.file_type === 'video' ||
      photo.mime_type?.startsWith('video/') ||
      VIDEO_EXTENSIONS.some(ext =>
        photo.path?.toLowerCase().endsWith(ext) ||
        photo.filename?.toLowerCase().endsWith(ext)
      );

    if (isVideo) {
      setHighResStatus('loaded');
      setCurrentHighResUrl(null);
      return;
    }

    // Reset state every time the URL changes (new photo opened)
    setHighResStatus('loading');
    setCurrentHighResUrl(null);

    // Photos already at or below the mid-tier resolution gain nothing from it.
    const maxDim = Math.max(photo.width ?? 0, photo.height ?? 0);
    const skipMidTier = maxDim > 0 && maxDim <= 2048;
    const useMid = !skipMidTier && midResUrl !== highResUrl;

    let active = true;
    let fullLoaded = false;

    if (highResUrl) {
      const full = new Image();
      full.onload = () => {
        if (!active) return;
        console.debug(
          `[useImageHighRes] photo.id=${photo.id} — ✓ full-res loaded: ${highResUrl}`
        );
        fullLoaded = true;
        setCurrentHighResUrl(highResUrl);
        setHighResStatus('loaded');
      };
      full.onerror = () => {
        if (!active) return;
        // Probe with a HEAD request to surface the actual HTTP status code in devtools
        fetch(highResUrl, { method: 'HEAD' })
          .then((r) => {
            console.warn(
              `[useImageHighRes] photo.id=${photo.id} — ✗ full-res FAILED ` +
                `(HTTP ${r.status} ${r.statusText}): ${highResUrl}. ` +
                `photo.url=${photo.url}, photo.path=${photo.path}`
            );
          })
          .catch(() => {
            console.warn(
              `[useImageHighRes] photo.id=${photo.id} — ✗ full-res FAILED (network error): ${highResUrl}. ` +
                `photo.url=${photo.url}, photo.path=${photo.path}`
            );
          });
        if (!useMid) setHighResStatus('error');
      };
      full.src = highResUrl;
    }

    if (useMid) {
      const mid = new Image();
      mid.onload = () => {
        // Never overwrite the full-res if it already won the race.
        if (!active || fullLoaded) return;
        setCurrentHighResUrl((prev) => prev ?? midResUrl);
        setHighResStatus('loaded');
      };
      mid.onerror = () => {
        // Mid-tier is best-effort; only fatal when it's the sole source (HEIC).
        if (active && !highResUrl) setHighResStatus('error');
      };
      mid.src = midResUrl;
    }

    if (!highResUrl && !useMid) {
      console.warn(
        `[useImageHighRes] photo.id=${photo.id} — no high-res URL available, falling back to thumbnail.`
      );
      setHighResStatus('error');
    }

    return () => {
      // Mark stale so in-flight onload/onerror don't update state after cleanup.
      // Also clears the effect guard — React StrictMode will remount and
      // re-trigger this effect correctly on the second mount.
      active = false;
    };
  }, [highResUrl, midResUrl, photo.id, photo.width, photo.height]);

  return {
    highResStatus,
    currentHighResUrl,
    highResUrl,
  };
};
