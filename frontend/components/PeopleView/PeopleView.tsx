import React, { useEffect, useCallback } from 'react';
import { useSearchParams } from 'react-router-dom';
import { Person, PeopleViewProps } from './types';
import { usePeople, usePersonPhotos, usePersonRename } from './hooks';
import { PersonGrid } from './PersonGrid';
import { PersonDetail } from './PersonDetail';

/**
 * PeopleView - Renders people view.
 */
export const PeopleView: React.FC<PeopleViewProps> = ({
  onPhotoClick,
  onPhotosLoaded,
}) => {
  const [searchParams, setSearchParams] = useSearchParams();
  const personIdParam = searchParams.get('personId');

  const { people, isLoading: peopleLoading, fetchPeople, deletePerson } = usePeople();
  const [selectedPerson, setSelectedPerson] = React.useState<Person | null>(null);

  const { photos: personPhotos, isLoading: photosLoading, fetchPhotos: fetchPersonPhotos } = usePersonPhotos(selectedPerson);

  const handleRenameSuccess = useCallback(
    (personId: number | string, newName: string) => {
      fetchPeople();
      if (selectedPerson && (String(selectedPerson.id) === String(personId) || selectedPerson.uuid === String(personId))) {
        setSelectedPerson((prev) => (prev ? { ...prev, name: newName } : null));
      }
    },
    [fetchPeople, selectedPerson]
  );

  const {
    editingId,
    editName,
    setEditName,
    startRename,
    cancelRename,
    saveRename,
  } = usePersonRename(handleRenameSuccess);

  // Handle URL param for selected person
  useEffect(() => {
    if (personIdParam && people.length > 0 && !selectedPerson) {
      /**
       * p - Performs p.
       */
      const p = people.find((p) => String(p.id) === personIdParam || p.uuid === personIdParam);
      if (p) {
        setSelectedPerson(p);
      }
    }
  }, [personIdParam, people, selectedPerson]);

  // Notify parent when photos load
  useEffect(() => {
    if (selectedPerson && !photosLoading) {
      onPhotosLoaded?.(personPhotos);
    }
  }, [selectedPerson, personPhotos, photosLoading, onPhotosLoaded]);

  const handlePersonClick = useCallback(
    (person: Person) => {
      setSelectedPerson(person);
      setSearchParams({ personId: person.uuid || String(person.id) });
    },
    [setSearchParams]
  );

  /**
   * handleBack - Handles back.
   */
  const handleBack = useCallback(() => {
    setSelectedPerson(null);
    setSearchParams({});
    onPhotosLoaded?.([]);
  }, [setSearchParams, onPhotosLoaded]);

  /**
   * handleDeletePerson - Removes a person, then returns to the people grid.
   */
  const handleDeletePerson = useCallback(
    async (person: Person) => {
      await deletePerson(person);
      setSelectedPerson(null);
      setSearchParams({});
      onPhotosLoaded?.([]);
      fetchPeople();
    },
    [deletePerson, setSearchParams, onPhotosLoaded, fetchPeople]
  );

  /**
   * handleNotAFace - Dismisses a person card as a false detection (e.g. a
   * fruit bunch), so it never re-enters clustering.
   */
  const handleNotAFace = useCallback(
    async (person: Person) => {
      const confirmed = window.confirm(
        `Remove "${person.name}" from People as a false detection? Its faces will be marked as not-a-face and never re-clustered.`
      );
      if (!confirmed) return;
      await deletePerson(person);
      fetchPeople();
    },
    [deletePerson, fetchPeople]
  );

  if (selectedPerson) {
    return (
      <PersonDetail
        person={selectedPerson}
        photos={personPhotos}
        isLoading={photosLoading}
        onBack={handleBack}
        onPhotoClick={onPhotoClick}
        onRefreshPhotos={fetchPersonPhotos}
        onDelete={handleDeletePerson}
      />
    );
  }

  return (
    <PersonGrid
      people={people}
      isLoading={peopleLoading}
      editingId={editingId}
      editName={editName}
      onPersonClick={handlePersonClick}
      onRefresh={fetchPeople}
      onStartRename={startRename}
      onCancelRename={cancelRename}
      onSaveRename={saveRename}
      onEditNameChange={setEditName}
      onHidePerson={handleNotAFace}
    />
  );
};
