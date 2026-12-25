import { ChevronLeft, FolderOpen, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { ObjectSummary } from '@/entities/game-object';
import type { WorkspaceExplorerNode } from '@/shared/api/tauri/bindings';

interface LocalModLinkPickerProps {
  objects: ObjectSummary[];
  linkObjectPath: string;
  drillPath: string;
  linkSearch: string;
  loadingLocalMods: boolean;
  loadingMore: boolean;
  hasMore: boolean;
  localMods: WorkspaceExplorerNode[];
  linkingModPath: string | null;
  onChangeObjectPath: (path: string) => void;
  onChangeSearch: (query: string) => void;
  onOpenContainer: (node: WorkspaceExplorerNode) => void;
  onNavigateUp: () => void;
  onLoadMore: () => void;
  onLinkNode: (node: WorkspaceExplorerNode) => void;
  onClose: () => void;
}

export function LocalModLinkPicker({
  objects,
  linkObjectPath,
  drillPath,
  linkSearch,
  loadingLocalMods,
  loadingMore,
  hasMore,
  localMods,
  linkingModPath,
  onChangeObjectPath,
  onChangeSearch,
  onOpenContainer,
  onNavigateUp,
  onLoadMore,
  onLinkNode,
  onClose,
}: LocalModLinkPickerProps) {
  const { t } = useTranslation('discover');

  return (
    <section className="space-y-3 rounded-xl border border-primary/30 bg-base-200 p-4 text-xs">
      <div className="flex items-center justify-between gap-2">
        <span className="font-semibold text-base-content">
          {t('detail.link_local_picker_title', 'Link this GameBanana mod to an existing local mod')}
        </span>
        <button type="button" className="btn btn-ghost btn-xs" onClick={onClose}>
          <X className="h-3.5 w-3.5" />
        </button>
      </div>
      <div className="flex flex-wrap gap-2">
        <select
          className="select select-bordered select-xs min-w-40"
          value={linkObjectPath}
          onChange={(e) => onChangeObjectPath(e.target.value)}
        >
          <option value="">{t('detail.link_local_all_objects', 'All objects')}</option>
          {objects.map((obj) => (
            <option key={obj.id} value={obj.folder_path}>
              {obj.name}
            </option>
          ))}
        </select>
        <input
          type="search"
          className="input input-bordered input-xs flex-1"
          placeholder={t('detail.link_local_search', 'Filter local mod folders...')}
          value={linkSearch}
          onChange={(e) => onChangeSearch(e.target.value)}
        />
      </div>
      {drillPath && (
        <div className="flex items-center gap-2 text-[11px] text-base-content/75">
          <button type="button" className="btn btn-ghost btn-xs gap-1" onClick={onNavigateUp}>
            <ChevronLeft className="h-3.5 w-3.5" />
            <span>{t('detail.link_local_back', 'Up')}</span>
          </button>
          <span className="truncate font-mono">{drillPath}</span>
        </div>
      )}
      <div className="max-h-48 space-y-1 overflow-y-auto rounded-lg border border-base-content/10 bg-base-100 p-2">
        {loadingLocalMods ? (
          <p className="py-2 text-center text-base-content/60">
            {t('common:status.loading', 'Loading...')}
          </p>
        ) : localMods.length === 0 ? (
          <p className="py-2 text-center text-base-content/50">
            {t('detail.link_local_empty', 'No matching local mod folders found.')}
          </p>
        ) : (
          <>
            {localMods.map((node) => {
              const isContainer = node.node_kind === 'container';
              return (
                <div
                  key={node.path}
                  className="flex items-center justify-between gap-2 rounded px-2 py-1 hover:bg-base-200/70"
                >
                  {isContainer ? (
                    <button
                      type="button"
                      onClick={() => onOpenContainer(node)}
                      className="min-w-0 flex-1 text-left"
                    >
                      <div className="flex items-center gap-1.5 truncate font-medium">
                        <FolderOpen className="h-3.5 w-3.5 shrink-0 text-primary" />
                        <span className="truncate">{node.display_name || node.name}</span>
                      </div>
                      <div className="truncate font-mono text-[10px] text-base-content/55">
                        {node.folder_name}
                      </div>
                    </button>
                  ) : (
                    <div className="min-w-0 flex-1">
                      <div className="truncate font-medium">{node.display_name || node.name}</div>
                      <div className="truncate font-mono text-[10px] text-base-content/55">
                        {node.folder_name}
                      </div>
                    </div>
                  )}
                  {isContainer ? (
                    <button
                      type="button"
                      className="btn btn-ghost btn-xs shrink-0"
                      onClick={() => onOpenContainer(node)}
                    >
                      {t('detail.link_local_open_folder', 'Open')}
                    </button>
                  ) : (
                    <button
                      type="button"
                      className="btn btn-primary btn-xs shrink-0"
                      disabled={linkingModPath !== null}
                      onClick={() => onLinkNode(node)}
                    >
                      {t('detail.link_local_select', 'Link')}
                    </button>
                  )}
                </div>
              );
            })}
            {hasMore && (
              <div className="pt-1 text-center">
                <button
                  type="button"
                  className="btn btn-ghost btn-xs"
                  disabled={loadingMore}
                  onClick={onLoadMore}
                >
                  {loadingMore
                    ? t('common:status.loading', 'Loading...')
                    : t('detail.link_local_load_more', 'Load more')}
                </button>
              </div>
            )}
          </>
        )}
      </div>
    </section>
  );
}
