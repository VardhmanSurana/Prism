import { useState, useEffect, useCallback } from 'react';
import { API_BASE } from '../../constants';
import { Photo } from '../../types';
import { Person } from './types';

/**
 * usePeople - Hook managing people state.
 */
export function usePeople() {
  const [people, setPeople] = useState<Person[]>([]);
  const [isLoading, setIsLoading] = useState(false);

  /**
   * fetchPeople - Retrieves fetch people.
   */
  const fetchPeople = useCallback(async () => {
    setIsLoading(true);
    try {
      const response = await fetch(`${API_BASE}/api/v1/people/`);
      if (!response.ok) {
        throw new Error(`Failed to fetch people (${response.status})`);
      }
      const data = await response.json();
      setPeople(Array.isArray(data) ? data : []);
    } catch (e) {
      console.error('Failed to fetch people', e);
      setPeople([]);
    } finally {
      setIsLoading(false);
    }
  }, []);

  useEffect(() => {
    fetchPeople();
  }, [fetchPeople]);

  /**
   * updatePersonName - Performs update person name.
   */
  const updatePersonName = useCallback((personId: number, newName: string) => {
    setPeople(prev =>
      prev.map(p => (p.id === personId ? { ...p, name: newName } : p))
    );
  }, []);

  /**
   * deletePerson - Removes a person and all their face associations.
   */
  const deletePerson = useCallback(async (person: Person) => {
    const personKey = person.uuid || person.id;
    const response = await fetch(`${API_BASE}/api/v1/people/${personKey}`, {
      method: 'DELETE',
    });
    if (!response.ok) {
      throw new Error(`Failed to delete person (${response.status})`);
    }
    setPeople(prev => prev.filter(p => p.id !== person.id));
  }, []);

  return { people, isLoading, fetchPeople, updatePersonName, deletePerson };
}

/**
 * usePersonPhotos - Hook managing person photos state.
 */
export function usePersonPhotos(person: Person | null) {
  const [photos, setPhotos] = useState<Photo[]>([]);
  const [isLoading, setIsLoading] = useState(false);

  /**
   * fetchPhotos - Retrieves fetch photos.
   */
  const fetchPhotos = useCallback(async () => {
    if (!person) return;

    setIsLoading(true);
    setPhotos([]);
    try {
      const personKey = person.uuid || person.id;
      const response = await fetch(`${API_BASE}/api/v1/people/${personKey}/photos`);
      if (response.ok) {
        const data = await response.json();
        const photos = data.photos || [];
        setPhotos(photos);
      }
    } catch (e) {
      console.error('Failed to fetch person photos', e);
    } finally {
      setIsLoading(false);
    }
  }, [person]);

  useEffect(() => {
    fetchPhotos();
  }, [fetchPhotos]);

  return { photos, isLoading, fetchPhotos };
}

/**
 * usePersonRename - Hook managing person rename state.
 */
export function usePersonRename(
  onSuccess: (personId: number | string, newName: string) => void
) {
  const [editingId, setEditingId] = useState<number | string | null>(null);
  const [editName, setEditName] = useState('');

  /**
   * startRename - Performs start rename.
   */
  const startRename = useCallback((person: Person) => {
    setEditingId(person.uuid || person.id);
    setEditName(person.name);
  }, []);

  /**
   * cancelRename - Performs cancel rename.
   */
  const cancelRename = useCallback(() => {
    setEditingId(null);
    setEditName('');
  }, []);

  const saveRename = useCallback(
    async (personId: number | string) => {
      if (!editName.trim()) return;

      try {
        const response = await fetch(
          `${API_BASE}/api/v1/people/${personId}/name`,
          {
            method: 'PUT',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ name: editName.trim() }),
          }
        );
        if (response.ok) {
          setEditingId(null);
          onSuccess(personId, editName.trim());
        }
      } catch (e) {
        console.error('Failed to rename person', e);
      }
    },
    [editName, onSuccess]
  );

  return {
    editingId,
    editName,
    setEditName,
    startRename,
    cancelRename,
    saveRename,
  };
}


/**
 * PendingFace - Mirrors the JSON returned by the backend face triage queue.
 */
export interface PendingFace {
  id: number;
  photo_id: number;
  person_id: number | null;
  candidate_name: string;
  person_avatar?: string | null;
  match_score: number | null;
  thumbnail: string | null;
  context_tag: string | null;
  shot_count: number;
}

/**
 * usePendingFaceQueue - Shared loader/feedback logic for the face triage queue.
 */
function usePendingFaceQueue(endpoint: string | null) {
  const [pendingFaces, setPendingFaces] = useState<PendingFace[]>([]);
  const [isLoading, setIsLoading] = useState(false);

  /**
   * fetchPendingFaces - Loads pending face assignments from the backend.
   */
  const fetchPendingFaces = useCallback(async () => {
    if (!endpoint) {
      setPendingFaces([]);
      return;
    }
    setIsLoading(true);
    try {
      const response = await fetch(endpoint);
      if (!response.ok) {
        throw new Error(`Failed to fetch pending faces (${response.status})`);
      }
      const data = await response.json();
      setPendingFaces(Array.isArray(data) ? data : []);
    } catch (e) {
      console.error('Failed to fetch pending faces', e);
      setPendingFaces([]);
    } finally {
      setIsLoading(false);
    }
  }, [endpoint]);

  useEffect(() => {
    fetchPendingFaces();
  }, [fetchPendingFaces]);

  /**
   * submitFeedback - Resolves a pending face and drops it from the local queue.
   */
  const submitFeedback = useCallback(async (pendingId: number, decision: 'same' | 'different' | 'reject') => {
    try {
      const response = await fetch(`${API_BASE}/api/v1/people/pending-faces/${pendingId}/feedback`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ decision }),
      });
      if (!response.ok) {
        throw new Error(`Failed to submit face feedback (${response.status})`);
      }
      setPendingFaces(prev => prev.filter(item => item.id !== pendingId));
      return true;
    } catch (e) {
      console.error('Failed to submit feedback', e);
      return false;
    }
  }, []);

  return { pendingFaces, isLoading, fetchPendingFaces, submitFeedback };
}

/**
 * usePendingFaces - Pending face assignments for a single person.
 */
export function usePendingFaces(personId: number | string | null) {
  return usePendingFaceQueue(
    personId === null ? null : `${API_BASE}/api/v1/people/${encodeURIComponent(String(personId))}/pending-faces`
  );
}

/**
 * useAllPendingFaces - Global face triage queue across the whole library.
 */
export function useAllPendingFaces() {
  return usePendingFaceQueue(`${API_BASE}/api/v1/people/pending-faces`);
}

