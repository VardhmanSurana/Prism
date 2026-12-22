import { getApiBase } from '@/constants';

export interface StoryResponse {
  story: string;
  source?: string;
  event_id?: number | null;
  photo_count?: number;
}

/**
 * The server returns plain-text bodies for errors (e.g. `400 Provide either
 * event_id or photo_ids`), so read the body and fall back to the status text.
 */
const readError = async (res: Response): Promise<string> => {
  try {
    const text = (await res.text()).trim();
    if (!text) return res.statusText || `Request failed (${res.status})`;
    try {
      const parsed = JSON.parse(text) as unknown;
      if (typeof parsed === 'string') return parsed;
      if (parsed && typeof parsed === 'object') {
        const record = parsed as Record<string, unknown>;
        if (typeof record.error === 'string') return record.error;
        if (typeof record.message === 'string') return record.message;
      }
    } catch {
      // Plain text body — use it as-is.
    }
    return text;
  } catch {
    return res.statusText || `Request failed (${res.status})`;
  }
};

/**
 * Ask the local LLM to write a recap for an event album. Stores the result on
 * the event row so a reload can read it back with `fetchEventStory`.
 */
export async function generateEventStory(eventId: number): Promise<StoryResponse> {
  const res = await fetch(`${getApiBase()}/api/v1/stories/generate`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ event_id: eventId }),
  });
  if (!res.ok) throw new Error(await readError(res));
  return (await res.json()) as StoryResponse;
}

/**
 * Read the stored story for an event, or `null` when none has been generated.
 */
export async function fetchEventStory(eventId: number): Promise<StoryResponse | null> {
  const res = await fetch(`${getApiBase()}/api/v1/stories/event/${eventId}`);
  if (res.status === 404) return null;
  if (!res.ok) throw new Error(await readError(res));
  return (await res.json()) as StoryResponse;
}
