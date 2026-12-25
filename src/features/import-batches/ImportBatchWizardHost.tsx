import { useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '@/app/store';
import { formatAppError } from '../../shared/lib/appError';
import { useDialogSync } from '@/shared/lib/hooks/useDialogSync';
import { toast } from '@/shared/ui/toast';
import { commands, type BundleFolderKind } from '../../shared/api/tauri/bindings';
import {
  ImportBatchWizard,
  needsMetadataRecovery,
} from '@/features/match-wizard/@x/import-batches';
import { ImportBatchAnalysisFeedback } from './ImportBatchAnalysisFeedback';
import { classifyBundleFrameworksForGame } from './frameworkClassify';
import { normalizePathSlashes } from '@/shared/lib/pathKey';
import { useImportBatchWizardHost } from './useImportBatchWizardHost';

function normalizeFsPath(path: string): string {
  return normalizePathSlashes(path).toLowerCase();
}

export function ImportBatchWizardHost() {
  const { t } = useTranslation(['match_wizard']);
  const workspaceView = useAppStore((state) => state.workspaceView ?? 'dashboard');
  const preflightRef = useRef<HTMLDialogElement>(null);
  const {
    batch,
    resumableBatch,
    objects,
    schema,
    busyItemId,
    report,
    loading,
    extractionProgress,
    passwordRequest,
    libraryPreflight,
    phase,
    executeLaunch,
    retryWithPassword,
    cancelPasswordImport,
    analyzeBatch,
    updateItem,
    runBulkUpdates,
    applyBatchDecisions,
    dismissLibraryPreflight,
    startLibraryClassification,
    commitBatch,
    retryItemRecovery,
    relinkCollectionReferences,
    setRelinkCollectionReferences,
    cancelBatch,
    closeWizard,
    clearReport,
  } = useImportBatchWizardHost();
  useDialogSync(preflightRef, phase === 'library_prompt' && Boolean(libraryPreflight));
  const [frameworkKindsByItemId, setFrameworkKindsByItemId] = useState<
    Record<string, BundleFolderKind>
  >({});

  const batchGameId = batch?.gameId ?? null;
  const isOpen = phase !== 'idle';
  const stagedItemsKey = useMemo(() => {
    if (!batch) return '';
    const stagedPairs = batch.items
      .filter((item): item is typeof item & { stagingPath: string } => Boolean(item.stagingPath))
      .map((item) => [item.id, item.stagingPath] as const);
    return stagedPairs.length === 0 ? '' : JSON.stringify(stagedPairs);
  }, [batch]);

  useEffect(() => {
    if (!batchGameId || !stagedItemsKey || !isOpen) {
      setFrameworkKindsByItemId({});
      return;
    }
    const itemsWithPaths = (JSON.parse(stagedItemsKey) as Array<[string, string]>).map(
      ([id, stagingPath]) => ({ id, stagingPath }),
    );
    if (itemsWithPaths.length === 0) {
      setFrameworkKindsByItemId({});
      return;
    }
    let active = true;
    const bundlePaths = itemsWithPaths.map((item) => item.stagingPath);
    void classifyBundleFrameworksForGame(batchGameId, bundlePaths)
      .then((results) => {
        if (!active || !Array.isArray(results) || results.length === 0) return;
        const kindByPath = new Map<string, BundleFolderKind>();
        for (const entry of results) {
          if (entry.kind !== 'standalone_mod') {
            kindByPath.set(normalizeFsPath(entry.path), entry.kind);
          }
        }
        if (kindByPath.size === 0) {
          setFrameworkKindsByItemId({});
          return;
        }
        const next: Record<string, BundleFolderKind> = {};
        for (const item of itemsWithPaths) {
          const kind = kindByPath.get(normalizeFsPath(item.stagingPath));
          if (kind) next[item.id] = kind;
        }
        setFrameworkKindsByItemId(next);
      })
      .catch((error: unknown) => {
        console.warn('Could not classify bundle frameworks', error);
        if (active) setFrameworkKindsByItemId({});
      });
    return () => {
      active = false;
    };
  }, [batchGameId, isOpen, stagedItemsKey]);

  const feedback = (
    <ImportBatchAnalysisFeedback
      progress={extractionProgress}
      passwordError={passwordRequest?.errorMessage ?? null}
      loading={loading}
      onPasswordRetry={retryWithPassword}
      onCancel={cancelPasswordImport}
    />
  );

  if (phase === 'analyzing' || phase === 'checking_library' || phase === 'refreshing_matches') {
    return (
      <>
        <div className="fixed inset-0 z-[var(--workspace-layer-overlay)] grid place-items-center bg-black/30">
          <div className="text-center">
            <span className="loading loading-spinner loading-lg text-primary" />
            <p className="mt-3 text-sm text-base-content/80">
              {t(
                phase === 'checking_library'
                  ? 'checking_library'
                  : phase === 'refreshing_matches'
                    ? 'refreshing_matches'
                    : 'importing',
              )}
            </p>
          </div>
        </div>
        {feedback}
      </>
    );
  }

  if (phase === 'library_prompt' && libraryPreflight) {
    return (
      <dialog
        ref={preflightRef}
        className="modal modal-bottom sm:modal-middle"
        aria-labelledby="library-preflight-title"
        onCancel={(event) => {
          event.preventDefault();
          dismissLibraryPreflight();
        }}
      >
        <div className="modal-box max-w-md border border-base-content/10 bg-base-100 p-5 shadow-none">
          <h2 id="library-preflight-title" className="text-lg font-bold">
            {t('library_preflight.title', { count: libraryPreflight.items.length })}
          </h2>
          <p className="mt-1 text-sm text-base-content/60">
            {t('library_preflight.summary', {
              high: libraryPreflight.highCount,
              medium: libraryPreflight.mediumCount,
            })}
          </p>
          <div className="modal-action mt-5">
            <button type="button" className="btn btn-ghost" onClick={dismissLibraryPreflight}>
              {t('library_preflight.later')}
            </button>
            <button type="button" className="btn btn-primary" onClick={startLibraryClassification}>
              {t('library_preflight.review', { count: libraryPreflight.items.length })}
            </button>
          </div>
        </div>
        <form method="dialog" className="modal-backdrop">
          <button type="button" tabIndex={-1} aria-hidden="true" onClick={dismissLibraryPreflight}>
            {t('library_preflight.later')}
          </button>
        </form>
      </dialog>
    );
  }

  if (phase === 'classifying_library') return null;

  if (!batch || phase === 'idle') {
    if (!resumableBatch || workspaceView === 'mod-inbox') return null;
    return (
      <button
        type="button"
        className="btn btn-primary fixed bottom-5 right-5 z-50 shadow-xl"
        onClick={() => void executeLaunch({ kind: 'existing', batchId: resumableBatch.id })}
      >
        {t('resume_import', { count: resumableBatch.items.length })}
      </button>
    );
  }

  return (
    <>
      <ImportBatchWizard
        batch={batch}
        schema={schema}
        objects={objects}
        busyItemId={busyItemId}
        frameworkKindsByItemId={frameworkKindsByItemId}
        report={report}
        onReviewRemaining={clearReport}
        onClassify={(item, category, subCategory, metadata) =>
          updateItem(item.id, async () => {
            await commands.setImportItemClassification({
              itemId: item.id,
              category,
              subCategory,
              metadata,
            });
            await commands.refreshImportItemSuggestions(item.id);
          })
        }
        onChooseDestination={(item, suggestion, decision) =>
          updateItem(item.id, () =>
            commands.setImportItemDecision({
              itemId: item.id,
              decision,
              destinationObjectId: suggestion.objectId,
              destinationPath: suggestion.targetPath,
              canonicalEntryKey: suggestion.canonicalEntryKey,
              matchedAlias:
                item.canonicalSuggestions.find(
                  (candidate) => candidate.entryKey === suggestion.canonicalEntryKey,
                )?.matchedAlias ?? null,
            }),
          )
        }
        onChooseManualTarget={(item, objectId, decision) =>
          updateItem(item.id, () =>
            commands.setImportItemDecision({
              itemId: item.id,
              decision:
                decision ??
                (batch.targetMode === 'specific' && objectId === batch.targetObjectId
                  ? 'keep_specific_target'
                  : 'reallocate'),
              destinationObjectId: objectId,
              destinationPath: null,
              canonicalEntryKey: null,
              matchedAlias: null,
            }),
          )
        }
        onSkip={(item) =>
          updateItem(item.id, () =>
            commands.setImportItemDecision({
              itemId: item.id,
              decision: 'skip',
              destinationObjectId: null,
              destinationPath: null,
              canonicalEntryKey: null,
              matchedAlias: null,
            }),
          )
        }
        onRename={(item, plannedName) =>
          updateItem(item.id, async () => {
            const renamed = await commands.renameImportItemPlan({ itemId: item.id, plannedName });
            if (renamed.matchCategory) await commands.refreshImportItemSuggestions(item.id);
          })
        }
        onRetry={(item) => {
          if (needsMetadataRecovery(item)) {
            return retryItemRecovery(item.id);
          }
          return updateItem(item.id, () =>
            item.matchCategory
              ? commands.refreshImportItemSuggestions(item.id)
              : analyzeBatch(batch.id, null),
          );
        }}
        onRunBulkUpdates={runBulkUpdates}
        onChooseDecisionsBatch={applyBatchDecisions}
        onOpenInExplorer={(item) =>
          commands.revealImportSource(item.id).catch((error) => {
            toast.error(t('errors.update', { error: formatAppError(error) }));
          })
        }
        onOpenDestination={(item) =>
          commands.revealImportDestination(item.id).catch((error) => {
            toast.error(t('errors.update', { error: formatAppError(error) }));
          })
        }
        onLoadSourcePreview={(item) => commands.getImportSourcePreview(item.id)}
        onCommit={commitBatch}
        relinkCollectionReferences={relinkCollectionReferences}
        onRelinkCollectionReferencesChange={setRelinkCollectionReferences}
        onCancel={cancelBatch}
        onClose={closeWizard}
      />
      {feedback}
    </>
  );
}
