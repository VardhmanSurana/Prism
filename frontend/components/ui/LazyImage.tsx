import { useState, useEffect, useRef, memo, type FC } from 'react';
import { ImageOff } from 'lucide-react';
import { resolveUrl } from '../../constants';
import { putMedia, touchCachedMedia } from '../../services/offlineMediaCache';
import { useMobileStore } from '../../store/mobileStore';

interface LazyImageProps {
  src: string;
  srcSet?: string;
  fallbackSrc?: string;
  alt: string;
  className: string;
}

/**
 * LazyImage - Renders lazy image.
 */
export const LazyImage: FC<LazyImageProps> = memo(function LazyImage({ src, srcSet, fallbackSrc, alt, className }) {
  const [status, setStatus] = useState<'loading' | 'loaded' | 'error'>('loading');
  const [currentSrc, setCurrentSrc] = useState(src);
  const [isUsingFallback, setIsUsingFallback] = useState(false);
  const [isVisible, setIsVisible] = useState(false);
  const [offlineSrc, setOfflineSrc] = useState<string | null>(null);
  const containerRef = useRef<HTMLDivElement>(null);
  const imgRef = useRef<HTMLImageElement>(null);

  useEffect(() => {
    setCurrentSrc(src);
    setStatus('loading');
    setIsUsingFallback(false);
  }, [src]);

  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;

    if ('IntersectionObserver' in window) {
      const observer = new IntersectionObserver(
        (entries) => {
          if (entries[0].isIntersecting) {
            setIsVisible(true);
            observer.disconnect();
          }
        },
        { rootMargin: '300px' }
      );
      observer.observe(el);
      return () => observer.disconnect();
    } else {
      setIsVisible(true);
    }
  }, []);

  // Check if image is already loaded from cache
  useEffect(() => {
    if (isVisible && imgRef.current && imgRef.current.complete) {
      setStatus('loaded');
    }
  }, [currentSrc, isVisible]);

  /**
   * Offline fallback: when the network request fails, serve the blob from the
   * offline media cache (populated whenever an image loaded successfully).
   */
  useEffect(() => {
    if (!offlineSrc) return;
    return () => URL.revokeObjectURL(offlineSrc);
  }, [offlineSrc]);

  /**
   * handleError - Handles error.
   */
  const handleError = () => {
    if (fallbackSrc && !isUsingFallback) {
      setIsUsingFallback(true);
      setCurrentSrc(fallbackSrc);
      setStatus('loading');
      return;
    }
    const attempted = resolveUrl(currentSrc);
    void touchCachedMedia(attempted).then((blob) => {
      if (!blob) {
        setStatus('error');
        return;
      }
      setOfflineSrc(URL.createObjectURL(blob));
      setStatus('loading');
    });
  };

  const displayUrl = resolveUrl(currentSrc);

  return (
    <div ref={containerRef} className="relative w-full h-full overflow-hidden bg-[#0a0a0a] flex items-center justify-center">
      {isVisible && status !== 'error' && (
        <img
          ref={imgRef}
          src={offlineSrc ?? displayUrl}
          srcSet={isUsingFallback ? undefined : srcSet}
          onLoad={() => {
            setStatus('loaded');
            // Keep what loaded for the next offline session (bounded cache).
            if (!useMobileStore.getState().offlineCacheEnabled) return;
            void fetch(displayUrl, { credentials: 'include' })
              .then((response) => (response.ok ? response.blob() : null))
              .then((blob) => {
                if (blob) void putMedia(displayUrl, blob, blob.type);
              })
              .catch(() => {});
          }}
          onError={handleError}
          alt={alt}
          decoding="async"
          loading="lazy"
          className={`${className} transition-opacity duration-500 ease-out 
            ${status === 'loaded' ? 'opacity-100' : 'opacity-0'}`}
        />
      )}

      {status === 'loading' && (
        <div className="absolute inset-0 flex items-center justify-center bg-[#0c0c0c]">
          <div className="w-6 h-6 border-2 border-white/5 border-t-white/40 rounded-full animate-spin" />
        </div>
      )}

      {status === 'error' && (
        <div className="absolute inset-0 flex flex-col items-center justify-center bg-[#0c0c0c] text-white/20 p-4">
          <ImageOff size={24} strokeWidth={1.5} className="mb-2" />
          <span className="text-[10px] uppercase tracking-widest font-medium opacity-50">Load Error</span>
        </div>
      )}
    </div>
  );
});
