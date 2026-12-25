import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { Save, Loader2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '@/app/store';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { publishQueryInvalidations } from '@/shared/lib/queryRefresh';
import { AppModal } from '@/shared/ui/components/ui/AppModal';
import { toast } from '@/shared/ui/toast';
import { useCreateCollection } from '../hooks/useCollections';
import type { CollectionSaveMode } from '../types';

interface SaveCollectionModalProps {
  onClose: () => void;
  onSaved?: (collectionId: string) => void;
  saveMode?: CollectionSaveMode;
  sourceCollectionId?: string | null;
}

function buildDefaultCollectionName(): string {
  const now = new Date();
  const yyyy = now.getFullYear();
  const mm = String(now.getMonth() + 1).padStart(2, '0');
  const dd = String(now.getDate()).padStart(2, '0');
  const hh = String(now.getHours()).padStart(2, '0');
  const min = String(now.getMinutes()).padStart(2, '0');
  return `Preset ${yyyy}${mm}${dd}${hh}${min}`;
}

export function SaveCollectionModal({
  onClose,
  onSaved,
  saveMode = 'save_current_state',
  sourceCollectionId,
}: SaveCollectionModalProps) {
  const { t } = useTranslation('collections');
  const queryClient = useQueryClient();
  const activeGameId = useAppStore((state) => state.activeGameId);
  const [name, setName] = useState(buildDefaultCollectionName());
  const [saveActiveLooks, setSaveActiveLooks] = useState(false);
  const createMutation = useCreateCollection();
  const isSnapshotSave = saveMode === 'clone_snapshot';

  const handleSave = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!activeGameId || !name.trim()) return;

    createMutation.mutate(
      {
        gameId: activeGameId,
        name: name.trim(),
        saveMode,
        sourceCollectionId: sourceCollectionId ?? null,
      },
      {
        onSuccess: (result) => {
          const startedGameId = activeGameId;
          if (
            !isSnapshotSave &&
            saveActiveLooks &&
            typeof commands.saveAllActiveModsPreferencesCmd === 'function'
          ) {
            void commands
              .saveAllActiveModsPreferencesCmd(startedGameId, result.id)
              .then(() => {
                if (useAppStore.getState().activeGameId !== startedGameId) return;
                return publishQueryInvalidations(queryClient, [['modPreferences']], 'active');
              })
              .catch((error: unknown) => {
                if (useAppStore.getState().activeGameId !== startedGameId) return;
                toast.warning(
                  t('save.save_active_looks_failed', {
                    error: formatAppError(error),
                    defaultValue:
                      'Collection saved, but active looks could not be saved: {{error}}',
                  }),
                  5000,
                );
              });
          }
          onSaved?.(result.id);
          onClose();
        },
      },
    );
  };

  return (
    <AppModal
      open
      size="xs"
      portalTarget="body"
      disableClose={createMutation.isPending}
      onClose={onClose}
      title={
        <span id="save-collection-title" className="flex items-center gap-2 text-base font-medium">
          <Save size={16} className="text-base-content/60" />
          {isSnapshotSave
            ? t('save.snapshot_title', 'Save Snapshot as New Collection')
            : t('save.title')}
        </span>
      }
      description={
        isSnapshotSave
          ? t(
              'save.snapshot_desc',
              'Creates a new named collection from the selected stored snapshot.',
            )
          : t('save.desc')
      }
    >
      <form onSubmit={handleSave} className="space-y-4">
        <div className="form-control">
          <label className="label py-1">
            <span className="label-text font-medium text-base-content/80">{t('save.label')}</span>
          </label>
          <input
            className="input input-bordered w-full focus:border-primary"
            placeholder={t('save.placeholder')}
            value={name}
            onChange={(event) => setName(event.target.value)}
            autoFocus
            required
          />
        </div>

        {!isSnapshotSave && (
          <label className="flex cursor-pointer items-start gap-2 rounded-lg border border-base-content/10 bg-base-200/40 p-2.5 text-xs">
            <input
              type="checkbox"
              className="checkbox checkbox-primary checkbox-xs mt-0.5"
              checked={saveActiveLooks}
              onChange={(event) => setSaveActiveLooks(event.target.checked)}
            />
            <span className="text-base-content/80">
              {t(
                'save.save_active_looks_opt',
                'Save current in-game looks permanently into mod INI defaults',
              )}
            </span>
          </label>
        )}
        <div className="pt-1">
          <button
            type="submit"
            disabled={!name.trim() || createMutation.isPending}
            className="btn btn-primary w-full"
          >
            {createMutation.isPending ? (
              <>
                <Loader2 size={18} className="animate-spin" /> {t('save.actions.saving')}
              </>
            ) : (
              t('save.actions.save')
            )}
          </button>
        </div>
      </form>
    </AppModal>
  );
}
