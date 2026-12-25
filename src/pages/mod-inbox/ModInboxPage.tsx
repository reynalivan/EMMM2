import { Trash2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { openImportBatchWizard } from '@/features/import-batches';
import {
  WorkspacePageContent,
  WorkspacePageFrame,
} from '@/shared/ui/components/layout/WorkspacePageFrame';
import WorkspacePanelSkeleton from '@/shared/ui/components/ui/WorkspacePanelSkeleton';
import { ProcessedInboxSection } from './components/ProcessedInboxSection';
import { ReadyInboxSection } from './components/ReadyInboxSection';
import {
  DeleteProcessedDialog,
  MissingInboxState,
  ModInboxHeader,
  ModInboxTabs,
  NoGameState,
} from './ModInboxChrome';
import { useModInboxPage } from './useModInboxPage';

export default function ModInboxPage() {
  const { t } = useTranslation('mod_inbox');
  const {
    activeGameId,
    snapshot,
    activeTab,
    setActiveTab,
    readySelection,
    setReadySelection,
    processedSelection,
    setProcessedSelection,
    busyAction,
    confirmDelete,
    setConfirmDelete,
    loading,
    error,
    selectableReadyEntries,
    retainedProcessedSources,
    readyUsesVirtualList,
    processedUsesVirtualList,
    activeTabUsesVirtualList,
    allReadySelected,
    allProcessedSelected,
    getReadyScrollOffset,
    getProcessedScrollOffset,
    saveReadyScrollOffset,
    saveProcessedScrollOffset,
    toggleSelection,
    refresh,
    createFolder,
    createBatch,
    deleteProcessedSources,
    openInboxFolder,
    openDestinationInApp,
    openDestinationInExplorer,
    chooseInboxLocation,
  } = useModInboxPage();

  if (!activeGameId) {
    return <NoGameState />;
  }

  return (
    <WorkspacePageFrame
      context={
        snapshot ? (
          <ModInboxTabs
            activeTab={activeTab}
            readyCount={snapshot.readyEntries.length}
            processedCount={snapshot.processedSources.length}
            allSelected={activeTab === 'ready' ? allReadySelected : allProcessedSelected}
            selectionDisabled={
              activeTab === 'ready'
                ? selectableReadyEntries.length === 0
                : retainedProcessedSources.length === 0
            }
            loading={loading}
            onRefresh={() => void refresh()}
            onToggleSelectAll={() => {
              if (activeTab === 'ready') {
                setReadySelection(
                  allReadySelected
                    ? new Set()
                    : new Set(selectableReadyEntries.map((entry) => entry.entryKey)),
                );
                return;
              }
              setProcessedSelection(
                allProcessedSelected
                  ? new Set()
                  : new Set(retainedProcessedSources.map((source) => source.sourceId)),
              );
            }}
            selectionAction={
              activeTab === 'ready' ? (
                snapshot.rootState === 'ready' && snapshot.readyEntries.length > 0 ? (
                  <button
                    type="button"
                    className="btn btn-primary btn-sm"
                    disabled={busyAction !== null || readySelection.size === 0}
                    onClick={() => void createBatch()}
                  >
                    {busyAction === 'create-batch' && <span className="loading loading-spinner" />}
                    {busyAction === 'create-batch'
                      ? t('ready.preparing_review')
                      : t('ready.review_selected', { count: readySelection.size })}
                  </button>
                ) : null
              ) : processedSelection.size > 0 ? (
                <button
                  type="button"
                  className="btn btn-error btn-outline btn-sm gap-2"
                  disabled={busyAction !== null}
                  onClick={() => setConfirmDelete(true)}
                >
                  <Trash2 size={15} />
                  {t('processed.delete_selected', { count: processedSelection.size })}
                </button>
              ) : null
            }
            onChange={setActiveTab}
          />
        ) : undefined
      }
    >
      <ModInboxHeader
        snapshot={snapshot}
        onSettings={() => void chooseInboxLocation()}
        onOpen={() => void openInboxFolder()}
      />

      {error ? (
        <WorkspacePageContent>
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-error/25 bg-error/8 p-4">
            <span className="text-sm">{t('errors.load', { error })}</span>
            <button
              type="button"
              className="btn btn-error btn-outline btn-sm"
              onClick={() => void refresh()}
            >
              {t('actions.retry')}
            </button>
          </div>
        </WorkspacePageContent>
      ) : !snapshot && loading ? (
        <WorkspacePageContent>
          <WorkspacePanelSkeleton variant="inbox" />
        </WorkspacePageContent>
      ) : snapshot?.rootState === 'missing' ? (
        <MissingInboxState
          rootPath={snapshot.rootPath}
          creating={busyAction === 'create-folder'}
          onCreate={() => void createFolder()}
          onChooseLocation={() => void chooseInboxLocation()}
        />
      ) : snapshot ? (
        <WorkspacePageContent
          className={
            activeTabUsesVirtualList ? 'flex h-full min-h-0 flex-col overflow-hidden' : undefined
          }
        >
          {activeTab === 'ready' ? (
            <ReadyInboxSection
              entries={snapshot.readyEntries}
              readySelection={readySelection}
              usesVirtualList={readyUsesVirtualList}
              initialOffset={getReadyScrollOffset}
              onScrollOffsetChange={saveReadyScrollOffset}
              onToggleSelection={(key) => toggleSelection(key, setReadySelection)}
              onResumeBatch={(batchId) => openImportBatchWizard({ kind: 'existing', batchId })}
            />
          ) : (
            <ProcessedInboxSection
              sources={snapshot.processedSources}
              processedSelection={processedSelection}
              usesVirtualList={processedUsesVirtualList}
              initialOffset={getProcessedScrollOffset}
              onScrollOffsetChange={saveProcessedScrollOffset}
              onToggleSelection={(sourceId) => toggleSelection(sourceId, setProcessedSelection)}
              onOpenInApp={(destination) => void openDestinationInApp(destination)}
              onOpenInExplorer={(destination) => void openDestinationInExplorer(destination)}
            />
          )}
        </WorkspacePageContent>
      ) : null}

      {confirmDelete && (
        <DeleteProcessedDialog
          count={processedSelection.size}
          deleting={busyAction === 'delete-sources'}
          onCancel={() => setConfirmDelete(false)}
          onConfirm={() => void deleteProcessedSources()}
        />
      )}
    </WorkspacePageFrame>
  );
}
