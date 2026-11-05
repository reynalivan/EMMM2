import { StatePanel, SummaryStat } from './ApplyCollectionStatePanel';
import { ApplyPreviewSummary } from './ApplyPreviewSummary';
import { useMemo, useRef, useState, type SyntheticEvent } from 'react';
import { useDialogSync } from '@/shared/lib/hooks/useDialogSync';
import { createPortal } from 'react-dom';
import { AlertTriangle, CheckCircle2, Loader2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import {
  useApplyCollectionPreview,
  useApplyCollection,
  useApplyProgress,
  useReplaceCollectionWithCurrentState,
} from '../hooks/useCollections';
import { useAppStore } from '@/app/store';
import { ApplyCollectionActions } from './ApplyCollectionActions';
import { extractMissingModsPayload, formatAppError } from '../../../shared/lib/appError';
import type { ApplyResult } from '@/entities/collection';
import WorkspacePanelSkeleton from '@/shared/ui/components/ui/WorkspacePanelSkeleton';
import { formatWindowsPath } from '@/shared/lib/windowsPath';
import {
  buildApplyPreviewDiff,
  filterPreviewTreeToChanges,
  type ApplyPreviewChange,
} from '../applyPreviewDiff';

interface ApplyCollectionModalProps {
  collectionId: string;
  onClose: () => void;
}

const CURRENT_CHANGED_STATES: ReadonlySet<ApplyPreviewChange> = new Set([
  'will_disable',
  'will_enable',
]);
const TARGET_CHANGED_STATES: ReadonlySet<ApplyPreviewChange> = new Set([
  'will_enable',
  'will_disable',
  'missing',
  'excluded_by_safe_mode',
]);

export function ApplyCollectionModal({ collectionId, onClose }: ApplyCollectionModalProps) {
  const { t } = useTranslation(['collections', 'layout', 'common']);
  const activeGameId = useAppStore((state) => state.activeGameId);
  const [missingPaths, setMissingPaths] = useState<string[] | null>(null);
  const [result, setResult] = useState<ApplyResult | null>(null);
  const [previewMode, setPreviewMode] = useState<'full' | 'changes'>('changes');
  const applyMutation = useApplyCollection();
  const replaceMutation = useReplaceCollectionWithCurrentState();
  const dialogRef = useRef<HTMLDialogElement>(null);
  const isBusy = applyMutation.isPending || replaceMutation.isPending;
  useDialogSync(dialogRef, true);

  const handleClose = () => {
    if (!isBusy) onClose();
  };
  const handleCancel = (event: SyntheticEvent<HTMLDialogElement>) => {
    event.preventDefault();
    handleClose();
  };
  const previewQuery = useApplyCollectionPreview(activeGameId, collectionId);
  const progressQuery = useApplyProgress(activeGameId, applyMutation.isPending);
  const preview = previewQuery.data;
  const diff = useMemo(() => (preview ? buildApplyPreviewDiff(preview) : null), [preview]);
  const previewTrees = useMemo(() => {
    if (!preview || !diff || previewMode === 'full') {
      return {
        currentNodes: preview?.current_tree_nodes,
        targetNodes: preview?.target_tree_nodes,
      };
    }

    return {
      currentNodes: filterPreviewTreeToChanges(
        preview.current_tree_nodes,
        diff.currentChanges,
        CURRENT_CHANGED_STATES,
      ),
      targetNodes: filterPreviewTreeToChanges(
        preview.target_tree_nodes,
        diff.targetChanges,
        TARGET_CHANGED_STATES,
      ),
    };
  }, [diff, preview, previewMode]);

  const currentStateLabel = preview
    ? preview.current_state_name || t('collections:list.item.current_runtime', 'Current Runtime')
    : t('common:status.loading');

  const confirmApplyAction = async (ignoreMissing: boolean) => {
    if (!activeGameId) {
      return;
    }

    try {
      const applyResult = await applyMutation.mutateAsync({
        gameId: activeGameId,
        collectionId,
        ignoreMissing,
      });
      setMissingPaths(null);
      setResult(applyResult);
    } catch (error) {
      const missingMods = extractMissingModsPayload(error);
      if (missingMods) {
        setMissingPaths(missingMods.paths);
      }
    }
  };

  const updateOriginalCollection = () => {
    if (!activeGameId || !result?.partial_apply) {
      return;
    }

    replaceMutation.mutate(
      {
        gameId: activeGameId,
        collectionId,
      },
      {
        onSuccess: onClose,
      },
    );
  };

  if (previewQuery.isError) {
    return createPortal(
      <dialog ref={dialogRef} className="modal z-100" onCancel={handleCancel} onClose={handleClose}>
        <div className="modal-box max-w-lg border border-base-content/10 bg-base-100 shadow-none">
          <h3 className="flex items-center gap-2 text-base font-medium text-base-content">
            <AlertTriangle size={18} className="text-error" /> {t('collections:apply.failed.title')}
          </h3>
          <p className="py-4 text-sm text-base-content/80">{formatAppError(previewQuery.error)}</p>
          <div className="modal-action">
            <button className="btn btn-neutral" onClick={onClose}>
              {t('collections:apply.failed.close')}
            </button>
          </div>
        </div>
      </dialog>,
      document.body,
    );
  }

  return createPortal(
    <dialog ref={dialogRef} className="modal z-100" onCancel={handleCancel} onClose={handleClose}>
      <div className="modal-box flex min-h-[360px] max-h-[76vh] w-11/12 max-w-5xl flex-col border border-base-content/10 bg-base-100 p-0 shadow-none">
        <div className="flex shrink-0 items-center border-b border-base-content/10 bg-base-200 px-5 py-4">
          <div className="flex items-center gap-3 min-w-0">
            <div
              className={`w-8 h-8 rounded-lg flex items-center justify-center shrink-0 ${result ? 'bg-success/15 text-success' : 'bg-warning/15 text-warning'}`}
            >
              {result ? <CheckCircle2 size={17} /> : <AlertTriangle size={17} />}
            </div>
            <div className="min-w-0">
              <h3 className="font-semibold text-base truncate">
                {result
                  ? t('collections:apply.success.title', 'Collection Applied')
                  : preview
                    ? t('collections:apply.title', { name: preview.collection_name })
                    : t('collections:apply.title_loading')}
              </h3>
              <p className="text-xs text-base-content/60 mt-0.5">
                {result
                  ? t(
                      'collections:apply.success.desc',
                      'The collection runtime has been refreshed.',
                    )
                  : t('collections:apply.desc')}
              </p>
            </div>
          </div>
        </div>

        {preview && diff && !result && !missingPaths && (
          <ApplyPreviewSummary
            diff={diff}
            previewMode={previewMode}
            setPreviewMode={setPreviewMode}
            safeModeEnabled={preview.safe_mode_enabled}
          />
        )}

        <div className="flex-1 min-h-[180px] max-h-[55vh] overflow-hidden bg-base-100 flex">
          {previewQuery.isLoading ? (
            <div className="flex h-full w-full flex-col text-base-content/50" aria-busy="true">
              <WorkspacePanelSkeleton variant="preview" />
              <p className="px-6 pb-6 text-center text-sm">
                {t('collections:apply.actions.loading')}
              </p>
            </div>
          ) : missingPaths ? (
            <div className="w-full p-6 flex flex-col gap-4 justify-center">
              <div className="rounded-2xl border border-error/20 bg-error/8 p-4">
                <div className="text-sm font-semibold text-error/85">
                  {t('collections:apply.missing.title', 'Missing Mods')}
                </div>
                <div className="mt-1 text-xs text-base-content/65">
                  {t(
                    'collections:apply.missing.desc',
                    'Some saved mod folders no longer exist on disk.',
                  )}
                </div>
              </div>
              <div className="rounded-2xl border border-base-content/8 bg-base-200/40 p-4">
                <ul className="space-y-1 text-sm font-mono text-base-content/75">
                  {missingPaths.map((path) => (
                    <li key={path}>{formatWindowsPath(path)}</li>
                  ))}
                </ul>
              </div>
            </div>
          ) : result ? (
            <div className="w-full p-6 flex flex-col gap-4 justify-center">
              <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
                <SummaryStat
                  label={t('collections:apply.summary.enabled', 'Enabled')}
                  value={result.mods_enabled}
                />
                <SummaryStat
                  label={t('collections:apply.summary.disabled', 'Disabled')}
                  value={result.mods_disabled}
                />
              </div>
              <div className="rounded-2xl border border-success/20 bg-success/8 p-4">
                <div className="text-sm font-semibold text-success/85">
                  {result.final_state_name ?? preview?.collection_name}
                </div>
                <div className="mt-1 text-xs text-base-content/60">
                  {t('collections:apply.success.runtime', 'Runtime snapshot')}
                </div>
              </div>
              {result.partial_apply && (
                <div className="rounded-2xl border border-warning/20 bg-warning/8 p-4">
                  <div className="text-sm font-semibold text-warning/85">
                    {t('collections:apply.partial.title', 'Applied Available Files')}
                  </div>
                  <div className="mt-1 text-xs text-base-content/65">
                    {t(
                      'collections:apply.partial.desc',
                      'Some saved files were missing. The current state is unsaved until you update the original collection.',
                    )}
                  </div>
                  <ul className="mt-3 space-y-1 text-xs font-mono text-base-content/70">
                    {result.skipped_missing_paths.map((path) => (
                      <li key={path}>{formatWindowsPath(path)}</li>
                    ))}
                  </ul>
                </div>
              )}
              {result.warnings.length > 0 && (
                <div className="rounded-2xl border border-warning/20 bg-warning/8 p-4">
                  <div className="text-sm font-semibold text-warning/85">
                    {t('collections:apply.missing.title', 'Warnings')}
                  </div>
                  <ul className="mt-2 space-y-1 text-xs text-base-content/70">
                    {result.warnings.map((warning) => (
                      <li key={warning}>{warning}</li>
                    ))}
                  </ul>
                </div>
              )}
            </div>
          ) : preview ? (
            <div className="flex w-full min-w-0 divide-x divide-base-content/8">
              <StatePanel
                containerClass="bg-base-100/30"
                heading={t('collections:apply.panels.before', 'Current State')}
                title={currentStateLabel}
                titleClass="text-base-content/85"
                summary={preview.current_projected_state.summary}
                nodes={previewTrees.currentNodes}
                colorClass="text-error/70"
                emptyMessage={
                  previewMode === 'changes'
                    ? t('collections:apply.diff.empty_disable')
                    : t('collections:apply.panels.empty_before')
                }
                treeIdentity={`before:${collectionId}:${previewMode}`}
                nodeChanges={diff?.currentChanges}
                t={t}
              />

              <StatePanel
                containerClass="bg-base-200/20"
                heading={t('collections:apply.panels.after', 'Target State')}
                title={preview.collection_name}
                titleClass="text-primary"
                summary={preview.target_projected_state.summary}
                nodes={previewTrees.targetNodes}
                colorClass="text-success/70"
                emptyMessage={
                  previewMode === 'changes'
                    ? t('collections:apply.diff.empty_enable')
                    : t('collections:apply.panels.empty_after')
                }
                treeIdentity={`after:${collectionId}:${previewMode}`}
                nodeChanges={diff?.targetChanges}
                t={t}
              />
            </div>
          ) : null}
        </div>

        {applyMutation.isPending && (
          <div className="border-t border-base-content/5 bg-base-300/50 px-6 py-4">
            <div className="flex items-center gap-3">
              <Loader2 size={16} className="animate-spin text-warning" />
              <div className="flex-1">
                <div className="text-sm font-medium text-base-content/85">
                  {progressQuery.data?.phase ?? 'preparing'}
                </div>
                <div className="text-xs text-base-content/55">
                  {progressQuery.data?.current_item ?? t('collections:apply.actions.loading')}
                </div>
              </div>
              <div className="text-xs font-mono text-base-content/55">
                {progressQuery.data
                  ? `${progressQuery.data.completed}/${progressQuery.data.total || 0}`
                  : ''}
              </div>
            </div>
          </div>
        )}

        <ApplyCollectionActions
          result={result}
          missingPaths={missingPaths}
          isApplying={applyMutation.isPending}
          isReplacing={replaceMutation.isPending}
          isPreviewLoading={previewQuery.isLoading}
          onClose={handleClose}
          onDismissMissing={() => setMissingPaths(null)}
          onConfirm={() => {
            void confirmApplyAction(!!missingPaths);
          }}
          onUpdateOriginal={updateOriginalCollection}
        />
      </div>

      <form method="dialog" className="modal-backdrop">
        <button type="button" onClick={handleClose} disabled={isBusy}>
          {t('common:actions.close')}
        </button>
      </form>
    </dialog>,
    document.body,
  );
}
