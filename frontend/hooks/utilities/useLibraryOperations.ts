import { useState, useEffect } from 'react';
import { API_BASE } from '../../constants';
import { eventService } from '../../services/EventService';

interface UseLibraryOperationsProps {
  onConfirm: (config: {
    title: string;
    message: string;
    onConfirm: () => void;
    type: 'primary' | 'rose';
  }) => void;
  onResetSuccess?: () => void;
}

interface LibraryResetEventData {
  deleted_assets: number;
  locked_files_deleted: number;
}

/**
 * useLibraryOperations - Hook managing library operations.
 */
export const useLibraryOperations = ({ onConfirm, onResetSuccess }: UseLibraryOperationsProps) => {
  const [isResetting, setIsResetting] = useState(false);
  const [systemStatus, setSystemStatus] = useState<string | null>(null);

  useEffect(() => {
    /**
     * unsubscribe - Performs unsubscribe.
     */
    const unsubscribe = eventService.subscribe('library_reset', (event) => {
      const data = event as unknown as { data: LibraryResetEventData };
      const deletedAssets = data?.data?.deleted_assets ?? 0;
      const lockedFilesDeleted = data?.data?.locked_files_deleted ?? 0;
      setSystemStatus(`✓ Library reset complete. ${deletedAssets} assets, ${lockedFilesDeleted} locked files removed.`);
      setTimeout(() => {
        if (onResetSuccess) {
          onResetSuccess();
        } else {
          window.location.reload();
        }
      }, 1500);
    });
    return unsubscribe;
  }, [onResetSuccess]);

  /**
   * handleResetLibrary - Handles reset library.
   */
  const handleResetLibrary = () => {
    onConfirm({
      title: 'Reset Library',
      message:
        'Erase the library catalog? This removes every indexed photo and video, its AI analysis and face data, ' +
        'albums, events and edit projects, the generated thumbnail cache, and your watched-folder list — so ' +
        'nothing is re-imported on its own afterwards. Your original files stay on disk untouched, and Locked ' +
        'Folder encrypted copies are left as they are. This cannot be undone.',
      onConfirm: executeReset,
      type: 'rose'
    });
  };

  /**
   * executeReset - Performs execute reset.
   */
  const executeReset = async () => {
    setIsResetting(true);
    setSystemStatus('Resetting library...');
    try {
      const res = await fetch(`${API_BASE}/api/v1/settings/reset-library`, { method: 'POST' });
      if (!res.ok) {
        const text = await res.text();
        throw new Error(`Reset failed with status ${res.status}: ${text}`);
      }
      const data = await res.json();
      setSystemStatus(`✓ ${data.message}`);
      setTimeout(() => {
        if (onResetSuccess) {
          onResetSuccess();
        } else {
          window.location.reload();
        }
      }, 1500);
    } catch (e) {
      console.error('Failed to reset library', e);
      setSystemStatus(`✗ Reset failed: ${e instanceof Error ? e.message : 'Unknown error'}`);
    } finally {
      setIsResetting(false);
      setTimeout(() => setSystemStatus(null), 6000);
    }
  };

  /**
   * handleTriggerFaceSync - Handles trigger face sync.
   */
  const handleTriggerFaceSync = async () => {
    setSystemStatus('Initiating face discovery...');
    try {
      const res = await fetch(`${API_BASE}/api/v1/settings/trigger-face-sync`, { method: 'POST' });
      if (res.ok) {
        setSystemStatus('✓ Face discovery running in background');
      } else {
        setSystemStatus('✗ Failed to start face discovery');
      }
    } catch (e) {
      setSystemStatus('✗ Network error');
    }
    setTimeout(() => setSystemStatus(null), 4000);
  };

  return {
    isResetting,
    systemStatus,
    handleResetLibrary,
    handleTriggerFaceSync,
    setSystemStatus
  };
};
