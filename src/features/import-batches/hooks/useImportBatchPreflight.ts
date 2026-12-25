import { useCallback, type Dispatch, type MutableRefObject, type SetStateAction } from 'react';
import { useTranslation } from 'react-i18next';
import { commands } from '../../../shared/api/tauri/bindings';
import type { GameSchema, ImportBatch } from '../../../shared/api/tauri/bindings.gen';
import type { ObjectSummary } from '@/entities/game-object';
import { formatAppError } from '../../../shared/lib/appError';
import { resolveGameSchemaFromGames } from '@/shared/lib/gameSchema';
import { deferLibraryReminder } from '@/shared/lib/libraryReminder';
import { queryClient } from '@/shared/lib/queryClient';
import { toast } from '@/shared/ui/toast';
import { openObjectClassificationWizard } from '../classificationLauncher';
import type { ImportWizardPhase, LibraryPreflight } from '../useImportBatchWizardHost';

interface UseImportBatchPreflightOptions {
  libraryPreflight: LibraryPreflight | null;
  setLibraryPreflight: Dispatch<SetStateAction<LibraryPreflight | null>>;
  setBatch: Dispatch<SetStateAction<ImportBatch | null>>;
  setObjects: Dispatch<SetStateAction<ObjectSummary[]>>;
  setSchema: Dispatch<SetStateAction<GameSchema | null>>;
  setPhase: Dispatch<SetStateAction<ImportWizardPhase>>;
  launchGenerationRef: MutableRefObject<number>;
  preflightResolvedRef: MutableRefObject<boolean>;
  isCurrentScope: (generation: number, gameId?: string) => boolean;
  reloadBatchOnly: (
    batchId: string,
    generation: number,
    expectedGameId?: string,
  ) => Promise<ImportBatch | null>;
}

export function useImportBatchPreflight({
  libraryPreflight,
  setLibraryPreflight,
  setBatch,
  setObjects,
  setSchema,
  setPhase,
  launchGenerationRef,
  preflightResolvedRef,
  isCurrentScope,
  reloadBatchOnly,
}: UseImportBatchPreflightOptions) {
  const { t } = useTranslation(['match_wizard']);

  const loadContext = useCallback(
    async (next: ImportBatch, generation: number) => {
      const [page, games] = await Promise.all([
        commands.getObjectsCmd({
          game_id: next.gameId,
          search_query: null,
          object_type: null,
          meta_filters: null,
          sort_by: null,
          status_filter: null,
          has_updates_only: null,
        }),
        commands.getGames(),
      ]);
      if (!isCurrentScope(generation, next.gameId)) return;
      setObjects(page.objects);
      const loadedSchema = await resolveGameSchemaFromGames(queryClient, next.gameId, games);
      if (!isCurrentScope(generation, next.gameId)) return;
      setSchema(loadedSchema);
    },
    [isCurrentScope, setObjects, setSchema],
  );

  const showReview = useCallback(
    async (next: ImportBatch, generation: number) => {
      try {
        await commands.markImportBatchReviewStarted(next.id);
      } catch (error) {
        console.warn('Could not persist import review state', error);
      }
      if (!isCurrentScope(generation, next.gameId)) return;
      setLibraryPreflight(null);
      setBatch(next);
      setPhase('reviewing');
    },
    [isCurrentScope, setBatch, setLibraryPreflight, setPhase],
  );

  const prepareReview = useCallback(
    async (next: ImportBatch, generation: number) => {
      if (!isCurrentScope(generation, next.gameId)) return;
      await showReview(next, generation);
    },
    [isCurrentScope, showReview],
  );

  const dismissLibraryPreflight = useCallback(() => {
    if (!libraryPreflight || preflightResolvedRef.current) return;
    preflightResolvedRef.current = true;
    const generation = launchGenerationRef.current;
    const current = libraryPreflight;
    deferLibraryReminder(current.batch.gameId);
    void showReview(current.batch, generation);
  }, [launchGenerationRef, libraryPreflight, preflightResolvedRef, showReview]);

  const startLibraryClassification = useCallback(() => {
    if (!libraryPreflight || preflightResolvedRef.current) return;
    preflightResolvedRef.current = true;
    const generation = launchGenerationRef.current;
    const current = libraryPreflight;
    setLibraryPreflight(null);
    setPhase('classifying_library');
    openObjectClassificationWizard({
      gameId: current.batch.gameId,
      objectIds: current.items.map((item) => item.objectId),
      initialItems: current.items,
      onComplete: (result) => {
        if (!isCurrentScope(generation, current.batch.gameId)) return;
        if (result === 'cancelled') {
          void showReview(current.batch, generation);
          return;
        }
        setPhase('refreshing_matches');
        void (async () => {
          try {
            const refreshed = await commands.refreshImportBatchMatches(current.batch.id);
            if (!isCurrentScope(generation, current.batch.gameId)) return;
            setBatch(refreshed);
            await loadContext(refreshed, generation);
            await showReview(refreshed, generation);
          } catch (error) {
            if (!isCurrentScope(generation, current.batch.gameId)) return;
            toast.warning(
              t('library_preflight.refresh_failed', {
                error: formatAppError(error),
              }),
            );
            let fallbackBatch = current.batch;
            try {
              const latest = await reloadBatchOnly(
                current.batch.id,
                generation,
                current.batch.gameId,
              );
              if (latest) fallbackBatch = latest;
            } catch {
              // Fall back to the pre-refresh snapshot so the review modal remains accessible.
            }
            await showReview(fallbackBatch, generation);
          }
        })();
      },
    });
  }, [
    isCurrentScope,
    launchGenerationRef,
    libraryPreflight,
    loadContext,
    preflightResolvedRef,
    reloadBatchOnly,
    setBatch,
    setLibraryPreflight,
    setPhase,
    showReview,
    t,
  ]);

  return {
    loadContext,
    showReview,
    prepareReview,
    dismissLibraryPreflight,
    startLibraryClassification,
  };
}
