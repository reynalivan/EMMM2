import { useCallback, useEffect, useRef, useState } from 'react';
import { Channel } from '@tauri-apps/api/core';
import { useTranslation } from 'react-i18next';
import { commands } from '../../shared/api/tauri/bindings';
import type {
  ExtractionEvent,
  GameSchema,
  ImportBatch,
  ImportBatchReport,
  ObjectClassificationPreviewItem,
  SetImportItemDecisionInput,
} from '../../shared/api/tauri/bindings.gen';
import type { ObjectSummary } from '@/entities/game-object';
import {
  extractArchiveErrorKind,
  extractArchivePasswordErrorKind,
  formatAppError,
} from '../../shared/lib/appError';
import { isDemoMode } from '@/shared/lib/appMode';
import { queryClient } from '@/shared/lib/queryClient';
import { publishQueryScopes } from '@/shared/lib/queryRefresh';
import { toast } from '@/shared/ui/toast';
import { useAppStore } from '@/app/store';
import { type ExtractionProgress } from './ImportBatchAnalysisFeedback';
import { useImportBatchCommitActions } from './hooks/useImportBatchCommitActions';
import { useImportBatchPreflight } from './hooks/useImportBatchPreflight';
import { subscribeImportBatchWizard, type ImportBatchLaunchRequest } from './launcher';
import { needsSourceAnalysis } from './resume';

export type LibraryPreflight = {
  batch: ImportBatch;
  items: ObjectClassificationPreviewItem[];
  highCount: number;
  mediumCount: number;
};

export type ImportWizardPhase =
  | 'idle'
  | 'analyzing'
  | 'checking_library'
  | 'library_prompt'
  | 'classifying_library'
  | 'refreshing_matches'
  | 'reviewing';

export type PasswordRequest = {
  batchId: string;
  errorMessage: string;
};

export function useImportBatchWizardHost() {
  const { t } = useTranslation(['match_wizard']);
  const activeGameId = useAppStore((state) => state.activeGameId);
  const [prevGameId, setPrevGameId] = useState(activeGameId);
  const [batch, setBatch] = useState<ImportBatch | null>(null);
  const [resumableBatch, setResumableBatch] = useState<ImportBatch | null>(null);
  const [objects, setObjects] = useState<ObjectSummary[]>([]);
  const [schema, setSchema] = useState<GameSchema | null>(null);
  const [busyItemId, setBusyItemId] = useState<string | null>(null);
  const [report, setReport] = useState<ImportBatchReport | null>(null);
  const [loading, setLoading] = useState(false);
  const [extractionProgress, setExtractionProgress] = useState<ExtractionProgress | null>(null);
  const [passwordRequest, setPasswordRequest] = useState<PasswordRequest | null>(null);
  const [libraryPreflight, setLibraryPreflight] = useState<LibraryPreflight | null>(null);
  const [phase, setPhase] = useState<ImportWizardPhase>('idle');
  const [relinkByBatchId, setRelinkByBatchId] = useState<Record<string, boolean>>({});

  const launchGenerationRef = useRef(0);
  const activeGameIdRef = useRef(activeGameId);
  const suppressItemReloadRef = useRef(false);
  const preflightResolvedRef = useRef(false);
  const cancelInFlightRef = useRef(false);
  const phaseRef = useRef<ImportWizardPhase>(phase);

  if (prevGameId !== activeGameId) {
    setPrevGameId(activeGameId);
    setBatch(null);
    setResumableBatch(null);
    setObjects([]);
    setSchema(null);
    setBusyItemId(null);
    setReport(null);
    setLoading(false);
    setExtractionProgress(null);
    setPasswordRequest(null);
    setLibraryPreflight(null);
    setPhase('idle');
  }

  useEffect(() => {
    phaseRef.current = phase;
  }, [phase]);

  useEffect(() => {
    activeGameIdRef.current = activeGameId;
    preflightResolvedRef.current = false;
    cancelInFlightRef.current = false;
    return () => {
      launchGenerationRef.current += 1;
    };
  }, [activeGameId]);

  const formatImportError = useCallback(
    (error: unknown) => {
      const archiveError = extractArchiveErrorKind(error);
      return archiveError ? t(`errors.archive.${archiveError}`) : formatAppError(error);
    },
    [t],
  );

  const isCurrentScope = useCallback(
    (generation: number, gameId?: string) =>
      launchGenerationRef.current === generation &&
      (gameId === undefined || activeGameIdRef.current === gameId),
    [],
  );

  const reloadBatchOnly = useCallback(
    async (batchId: string, generation: number, expectedGameId?: string) => {
      const next = await commands.getImportBatch(batchId);
      if (!isCurrentScope(generation, expectedGameId ?? next.gameId)) {
        return null;
      }
      setBatch(next);
      return next;
    },
    [isCurrentScope],
  );

  const analyzeBatch = useCallback(
    async (batchId: string, archivePassword: string | null, generation: number) => {
      const onProgress = new Channel<ExtractionEvent>();
      onProgress.onmessage = (event) => {
        if (launchGenerationRef.current === generation) {
          setExtractionProgress(event.data);
        }
      };
      setExtractionProgress(null);

      try {
        const next = await commands.analyzeImportBatchWithOptions(
          { batchId, password: archivePassword, unpackNested: true },
          onProgress,
        );
        if (launchGenerationRef.current === generation) {
          setPasswordRequest(null);
        }
        return next;
      } catch (error) {
        const passwordKind = extractArchivePasswordErrorKind(error);
        if (passwordKind) {
          if (launchGenerationRef.current === generation) {
            setPasswordRequest({
              batchId,
              errorMessage: t(`errors.archive.${passwordKind}`),
            });
          }
          return null;
        }
        if (launchGenerationRef.current === generation) {
          setPasswordRequest(null);
        }
        throw error;
      } finally {
        if (launchGenerationRef.current === generation) {
          setExtractionProgress(null);
        }
      }
    },
    [t],
  );

  const { loadContext, prepareReview, dismissLibraryPreflight, startLibraryClassification } =
    useImportBatchPreflight({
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
    });

  const runLoadingAction = useCallback(
    async (
      generation: number,
      errorKey: 'errors.launch' | 'errors.update',
      action: () => Promise<void>,
      onError?: () => void,
    ) => {
      setLoading(true);
      try {
        await action();
      } catch (error) {
        if (launchGenerationRef.current === generation) {
          toast.error(t(errorKey, { error: formatImportError(error) }));
          onError?.();
        }
      } finally {
        if (launchGenerationRef.current === generation) {
          setLoading(false);
        }
      }
    },
    [formatImportError, t],
  );

  const executeLaunch = useCallback(
    async (request: ImportBatchLaunchRequest) => {
      const generation = ++launchGenerationRef.current;
      await runLoadingAction(
        generation,
        'errors.launch',
        async () => {
          setReport(null);
          setPasswordRequest(null);
          setLibraryPreflight(null);
          setPhase('analyzing');
          let next =
            request.kind === 'existing'
              ? await commands.getImportBatch(request.batchId)
              : await commands.createImportBatch({
                  gameId: request.gameId,
                  flow: request.flow,
                  targetMode: request.targetMode,
                  targetObjectId: request.targetObjectId ?? null,
                  targetSubpath: request.targetSubpath ?? null,
                  sources: request.paths.map((path) => ({ path, sourceKind: null })),
                });
          if (!isCurrentScope(generation, next.gameId)) return;
          if (needsSourceAnalysis(next)) {
            setBatch(next);
            try {
              const analyzed = await analyzeBatch(next.id, null, generation);
              if (!analyzed || !isCurrentScope(generation, analyzed.gameId)) return;
              next = analyzed;
            } catch (error) {
              const hasReviewablePartial =
                request.kind === 'existing' &&
                next.status === 'partial' &&
                next.items.some(
                  (item) =>
                    item.status !== 'failed' &&
                    item.status !== 'cancelled' &&
                    item.status !== 'done',
                );
              if (!hasReviewablePartial) {
                setBatch(null);
                throw error;
              }
              toast.warning(formatImportError(error));
            }
          }
          setBatch(next);
          await loadContext(next, generation);
          if (!isCurrentScope(generation, next.gameId)) return;
          await prepareReview(next, generation);
        },
        () => setPhase('idle'),
      );
    },
    [analyzeBatch, formatImportError, isCurrentScope, loadContext, prepareReview, runLoadingAction],
  );

  const retryWithPassword = useCallback(
    async (submittedPassword: string) => {
      if (!passwordRequest || loading) return;
      const generation = ++launchGenerationRef.current;
      await runLoadingAction(
        generation,
        'errors.launch',
        async () => {
          const next = await analyzeBatch(passwordRequest.batchId, submittedPassword, generation);
          if (!next || !isCurrentScope(generation, next.gameId)) return;
          setBatch(next);
          await loadContext(next, generation);
          if (!isCurrentScope(generation, next.gameId)) return;
          await prepareReview(next, generation);
        },
        () => {
          setPasswordRequest(null);
          const hasReviewableBatch = batch !== null && !needsSourceAnalysis(batch);
          if (!hasReviewableBatch) setBatch(null);
          setPhase(hasReviewableBatch ? 'reviewing' : 'idle');
        },
      );
    },
    [
      analyzeBatch,
      batch,
      isCurrentScope,
      loadContext,
      loading,
      passwordRequest,
      prepareReview,
      runLoadingAction,
    ],
  );

  const cancelPasswordImport = useCallback(async () => {
    if (!passwordRequest || loading) return;
    if (phaseRef.current === 'reviewing' && batch && !needsSourceAnalysis(batch)) {
      setPasswordRequest(null);
      return;
    }
    const generation = launchGenerationRef.current;
    await runLoadingAction(generation, 'errors.update', async () => {
      try {
        await commands.cancelImportBatch(passwordRequest.batchId);
      } catch (error) {
        const isStructuredIgnorable =
          typeof error === 'object' &&
          error !== null &&
          'type' in error &&
          (error.type === 'Cancelled' || error.type === 'NotFound');
        const message = formatAppError(error).toLocaleLowerCase();
        if (
          !isStructuredIgnorable &&
          !message.includes('cancel') &&
          !message.includes('not found')
        ) {
          throw error;
        }
      }
      if (launchGenerationRef.current !== generation) return;
      setBatch(null);
      setResumableBatch(null);
      setPasswordRequest(null);
      setPhase('idle');
      await publishQueryScopes(queryClient, ['modInbox']);
    });
  }, [batch, loading, passwordRequest, runLoadingAction]);

  const refreshResumableBatch = useCallback(async () => {
    if (!activeGameId) {
      setResumableBatch(null);
      return;
    }
    const requestedGameId = activeGameId;
    try {
      const latest = await commands.getLatestResumableImportBatch(requestedGameId);
      if (activeGameIdRef.current !== requestedGameId) return;
      setResumableBatch(latest);
    } catch (error) {
      console.warn('Could not load resumable import batch', error);
    }
  }, [activeGameId]);

  const activeBatchId = batch?.id ?? null;
  const activeBatchGameId = batch?.gameId ?? null;
  const activeBatchStatus = batch?.status ?? null;

  useEffect(() => {
    if (!activeBatchId) void refreshResumableBatch();
  }, [activeBatchId, refreshResumableBatch]);

  useEffect(
    () => subscribeImportBatchWizard((request) => void executeLaunch(request)),
    [executeLaunch],
  );

  useEffect(() => {
    if (
      isDemoMode ||
      !activeBatchId ||
      !activeBatchGameId ||
      !activeBatchStatus ||
      !['draft', 'analyzing'].includes(activeBatchStatus)
    ) {
      return;
    }
    let cancelled = false;
    let timer: number | undefined;
    const poll = () => {
      timer = window.setTimeout(() => {
        void reloadBatchOnly(activeBatchId, launchGenerationRef.current, activeBatchGameId)
          .catch((error) => {
            console.warn('Could not poll import batch', error);
          })
          .finally(() => {
            if (!cancelled) poll();
          });
      }, 1000);
    };
    poll();
    return () => {
      cancelled = true;
      if (timer !== undefined) window.clearTimeout(timer);
    };
  }, [activeBatchGameId, activeBatchId, activeBatchStatus, reloadBatchOnly]);

  const updateItem = useCallback(
    async (itemId: string, operation: () => Promise<unknown>): Promise<boolean> => {
      if (!activeBatchId || !activeBatchGameId) return false;
      const generation = launchGenerationRef.current;
      setBusyItemId(itemId);
      try {
        await operation();
        if (!suppressItemReloadRef.current) {
          await reloadBatchOnly(activeBatchId, generation, activeBatchGameId);
        }
        return true;
      } catch (error) {
        if (isCurrentScope(generation, activeBatchGameId)) {
          toast.error(t('errors.update', { error: formatAppError(error) }));
        }
        return false;
      } finally {
        if (isCurrentScope(generation, activeBatchGameId)) {
          setBusyItemId(null);
        }
      }
    },
    [activeBatchGameId, activeBatchId, isCurrentScope, reloadBatchOnly, t],
  );

  const runBulkUpdates = useCallback(
    async (operation: () => Promise<void>) => {
      if (!activeBatchId || !activeBatchGameId) return;
      const generation = launchGenerationRef.current;
      suppressItemReloadRef.current = true;
      try {
        await operation();
      } finally {
        suppressItemReloadRef.current = false;
        await reloadBatchOnly(activeBatchId, generation, activeBatchGameId).catch((error) => {
          if (isCurrentScope(generation, activeBatchGameId)) {
            toast.error(t('errors.update', { error: formatAppError(error) }));
          }
        });
      }
    },
    [activeBatchGameId, activeBatchId, isCurrentScope, reloadBatchOnly, t],
  );

  const applyBatchDecisions = useCallback(
    async (decisions: SetImportItemDecisionInput[]): Promise<boolean> => {
      if (!activeBatchId || !activeBatchGameId) return false;
      if (decisions.length === 0) return true;
      const generation = launchGenerationRef.current;
      try {
        const next = await commands.setImportBatchDecisions({
          batchId: activeBatchId,
          decisions,
        });
        if (isCurrentScope(generation, activeBatchGameId)) {
          setBatch(next);
        }
        return true;
      } catch (error) {
        if (isCurrentScope(generation, activeBatchGameId)) {
          toast.error(t('errors.update', { error: formatAppError(error) }));
        }
        return false;
      }
    },
    [activeBatchGameId, activeBatchId, isCurrentScope, t],
  );

  const { commitBatch, retryItemRecovery, cancelBatch } = useImportBatchCommitActions({
    batch,
    relinkByBatchId,
    launchGenerationRef,
    cancelInFlightRef,
    setBatch,
    setResumableBatch,
    setBusyItemId,
    setReport,
    setPhase,
    isCurrentScope,
    reloadBatchOnly,
    loadContext,
  });

  const closeWizard = useCallback(() => {
    launchGenerationRef.current += 1;
    preflightResolvedRef.current = false;
    cancelInFlightRef.current = false;
    setBatch(null);
    setBusyItemId(null);
    setReport(null);
    setLoading(false);
    setExtractionProgress(null);
    setPasswordRequest(null);
    setLibraryPreflight(null);
    setPhase('idle');
  }, []);

  return {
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
    analyzeBatch: (batchId: string, archivePassword: string | null) =>
      analyzeBatch(batchId, archivePassword, launchGenerationRef.current),
    updateItem,
    runBulkUpdates,
    applyBatchDecisions,
    dismissLibraryPreflight,
    startLibraryClassification,
    commitBatch,
    retryItemRecovery,
    relinkCollectionReferences: batch ? Boolean(relinkByBatchId[batch.id]) : false,
    setRelinkCollectionReferences: (next: boolean) => {
      if (!batch) return;
      setRelinkByBatchId((prev) => ({ ...prev, [batch.id]: next }));
    },
    cancelBatch,
    closeWizard,
    clearReport: () => setReport(null),
  };
}
