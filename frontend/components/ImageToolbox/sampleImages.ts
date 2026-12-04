import type { Photo } from '@/types';

export interface SampleToolboxImage {
  filename: string;
  url: string;
  name: string;
  width: number;
  height: number;
}

/**
 * Verified sample images exclusively from frontend/public/sample_images.
 */
export const SAMPLE_TOOLBOX_IMAGES: SampleToolboxImage[] = [
  {
    filename: 'nature.png',
    url: '/sample_images/nature.png',
    name: 'Nature Landscape',
    width: 1920,
    height: 1080,
  },
  {
    filename: 'pet.png',
    url: '/sample_images/pet.png',
    name: 'Pet Portrait',
    width: 1920,
    height: 1080,
  },
  {
    filename: 'woman.png',
    url: '/sample_images/woman.png',
    name: 'Studio Portrait',
    width: 1920,
    height: 1080,
  },
  {
    filename: 'ai_benchmark_sample.jpg',
    url: '/sample_images/ai_benchmark_sample.jpg',
    name: 'AI Benchmark Sample',
    width: 1920,
    height: 1080,
  },
  {
    filename: 'ai_full_scene.jpg',
    url: '/sample_images/ai_full_scene.jpg',
    name: 'AI Full Scene',
    width: 1920,
    height: 1080,
  },
  {
    filename: 'ai_multimodal_sample.jpg',
    url: '/sample_images/ai_multimodal_sample.jpg',
    name: 'AI Multimodal Sample',
    width: 1920,
    height: 1080,
  },
  {
    filename: 'nano_banana_text_1788802633367.jpg',
    url: '/sample_images/nano_banana_text_1788802633367.jpg',
    name: 'Nano Banana Text',
    width: 1920,
    height: 1080,
  },
];

/**
 * Array of photo representations for sample images, used for collage and album tools.
 */
export const SAMPLE_TOOLBOX_PHOTOS: Photo[] = SAMPLE_TOOLBOX_IMAGES.map((img, idx) => ({
  id: `sample-${idx + 1}-${img.filename.replace(/[^a-zA-Z0-9]/g, '-')}`,
  uuid: `sample-${idx + 1}`,
  url: img.url,
  path: img.url,
  width: img.width,
  height: img.height,
  aspect_ratio: img.width / img.height,
  date: '2025-01-01T00:00:00Z',
  filename: img.filename,
  isFavorite: false,
}));

/**
 * Helper to fetch a sample image and construct an UploadedFile object with an actual File blob.
 */
export async function createUploadedFileFromSample(sample: SampleToolboxImage): Promise<{
  id: string;
  name: string;
  url: string;
  file: File;
}> {
  const res = await fetch(sample.url);
  const blob = await res.blob();
  const file = new File([blob], sample.filename, {
    type: blob.type || (sample.filename.endsWith('.png') ? 'image/png' : 'image/jpeg'),
  });
  return {
    id: `sample-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
    name: sample.filename,
    url: sample.url,
    file,
  };
}
