import { X } from 'lucide-react';
import { useRef } from 'react';
import { useTranslation } from 'react-i18next';
import type { ModFolder, ObjectSummary } from '@/entities/game-object';
import { useDialogSync } from '@/shared/lib/hooks/useDialogSync';
import { LiquidSurface } from '@/shared/ui/liquid';
import { useEditObjectModalState } from '../hooks/useEditObjectModalState';
import { EditObjectTabAuto } from './EditObjectTabAuto';
import { EditObjectTabManual } from './EditObjectTabManual';
import { EditObjectTabThumbnail } from './EditObjectTabThumbnail';

interface EditObjectModalProps {
  open: boolean;
  object: ObjectSummary | ModFolder | null;
  onClose: () => void;
}

export default function EditObjectModal({ open, object, onClose }: EditObjectModalProps) {
  const { t } = useTranslation(['objects', 'common']);
  const dialogRef = useRef<HTMLDialogElement>(null);
  const {
    activeGame,
    gameSchema,
    form,
    isPending,
    isLoadingDetails,
    handleSubmit,
    isObject,
    activeTab,
    originalName,
    selectedThumbnailPath,
    thumbnailAction,
    selectedSyncEntry,
    dbSearch,
    setDbSearch,
    isDbOpen,
    setIsDbOpen,
    dbOptions,
    suggestions,
    isLoading,
    error,
    searchContainerRef,
    categoryFilters,
    displayThumbnail,
    handleTabSwitch,
    handleDbSelect,
    handleThumbnailClick,
    handleDeleteThumbnail,
  } = useEditObjectModalState(open, object, onClose);

  useDialogSync(dialogRef, open && Boolean(object));

  if (!open || !object) return null;

  return (
    <dialog
      ref={dialogRef}
      className="modal modal-bottom sm:modal-middle"
      aria-labelledby="edit-object-title"
      onClose={onClose}
    >
      <div className="modal-box relative flex h-[90vh] max-h-[90vh] w-11/12 max-w-2xl flex-col overflow-hidden border border-base-content/10 bg-base-100 shadow-none">
        <button
          className="btn btn-sm btn-circle btn-ghost absolute right-2 top-2 z-60"
          onClick={onClose}
          aria-label={t('common:actions.close')}
        >
          <X size={16} />
        </button>

        {/* Header with Context */}
        <h3 id="edit-object-title" className="mb-1 text-base font-medium">
          {t('edit_modal.title')}
        </h3>
        <p className="text-sm text-muted mb-4 truncate">
          {t('edit_modal.original')}:{' '}
          <span className="font-medium text-base-content">{originalName}</span>
        </p>

        {isLoadingDetails ? (
          <div className="flex justify-center p-8">{t('common:states.loading')}</div>
        ) : (
          <form onSubmit={handleSubmit} className="flex h-full min-h-0 flex-col gap-4">
            <div role="tablist" aria-label={t('edit_modal.title')}>
              <LiquidSurface
                liquidRole="control"
                className="rounded-[var(--radius-box)]"
                contentClassName="flex gap-1 p-1"
              >
                <button
                  type="button"
                  role="tab"
                  aria-selected={activeTab === 'manual'}
                  className={`flex min-h-8 items-center justify-center rounded-[calc(var(--radius-box)-0.25rem)] px-3 text-sm font-medium transition-[background-color,color] duration-150 ${
                    activeTab === 'manual'
                      ? 'bg-base-content/[0.08] text-base-content'
                      : 'text-base-content/55 hover:bg-base-content/[0.05] hover:text-base-content'
                  }`}
                  onClick={() => handleTabSwitch('manual')}
                >
                  {t('edit_modal.tabs.manual')}
                </button>
                <button
                  type="button"
                  role="tab"
                  aria-selected={activeTab === 'auto'}
                  disabled={!activeGame}
                  className={`flex min-h-8 items-center justify-center gap-2 rounded-[calc(var(--radius-box)-0.25rem)] px-3 text-sm font-medium transition-[background-color,color] duration-150 disabled:cursor-not-allowed disabled:opacity-50 ${
                    activeTab === 'auto'
                      ? 'bg-base-content/[0.08] text-base-content'
                      : 'text-base-content/55 hover:bg-base-content/[0.05] hover:text-base-content'
                  }`}
                  onClick={() => handleTabSwitch('auto')}
                >
                  {t('edit_modal.tabs.auto')}
                  {form.watch('is_auto_sync') ? (
                    <span className="badge badge-sm badge-success text-success-content">
                      {t('edit_modal.badges.active')}
                    </span>
                  ) : (
                    suggestions.length > 0 && (
                      <span className="badge badge-sm badge-secondary">{suggestions.length}</span>
                    )
                  )}
                </button>
              </LiquidSurface>
            </div>

            <div className="min-h-0 -mx-6 flex-1 overflow-y-scroll px-6 pt-4 [scrollbar-gutter:stable]">
              <div className="flex flex-col gap-6 md:flex-row">
                {/* Left Col (Visual): Fields */}
                {activeTab === 'auto' ? (
                  <EditObjectTabAuto
                    form={form}
                    gameSchema={gameSchema}
                    categoryFilters={categoryFilters}
                    selectedSyncEntry={selectedSyncEntry}
                    isDbOpen={isDbOpen}
                    setIsDbOpen={setIsDbOpen}
                    dbSearch={dbSearch}
                    setDbSearch={setDbSearch}
                    isLoading={isLoading}
                    dbOptions={dbOptions}
                    error={error}
                    suggestions={suggestions}
                    handleDbSelect={handleDbSelect}
                    searchContainerRef={searchContainerRef}
                  />
                ) : (
                  <EditObjectTabManual
                    form={form}
                    gameSchema={gameSchema}
                    categoryFilters={categoryFilters}
                    isObject={isObject}
                  />
                )}

                {/* Right Col (Visual): Thumbnail */}
                <EditObjectTabThumbnail
                  displayThumbnail={displayThumbnail}
                  selectedThumbnailPath={selectedThumbnailPath}
                  thumbnailAction={thumbnailAction}
                  activeTab={activeTab}
                  handleThumbnailClick={handleThumbnailClick}
                  handleDeleteThumbnail={handleDeleteThumbnail}
                />
              </div>
            </div>

            {form.formState.errors.root?.message && (
              <div role="alert" className="alert alert-error text-sm">
                <span>{form.formState.errors.root.message}</span>
              </div>
            )}

            <div className="modal-action mt-0 border-t border-base-content/10 bg-base-100 pt-4">
              <button type="button" className="btn" onClick={onClose} disabled={isPending}>
                {t('common:actions.cancel')}
              </button>
              <button
                type="submit"
                className="btn btn-primary min-w-30"
                disabled={isPending || (activeTab === 'auto' && !selectedSyncEntry)}
              >
                {isPending ? (
                  <span className="loading loading-spinner"></span>
                ) : (
                  t('common:actions.save_changes')
                )}
              </button>
            </div>
          </form>
        )}
      </div>
      <form method="dialog" className="modal-backdrop">
        <button onClick={onClose}>{t('common:actions.close')}</button>
      </form>
    </dialog>
  );
}
