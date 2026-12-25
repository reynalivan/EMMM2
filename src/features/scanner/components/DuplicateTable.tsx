'use no memo';

import {
  AlertCircle,
  CheckCircle,
  FileDiff,
  FolderOpen,
  Info,
  Layers,
  Link2,
  Trash2,
  X,
  ZoomIn,
} from 'lucide-react';
import { useCallback, useState, type CSSProperties } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';

import type { DupMemberContext, DupScanGroup, DuplicateSelection } from '@/entities/workspace';
import { formatBytes } from '../../../shared/lib/utils/formatters';
import { formatWindowsPath } from '@/shared/lib/windowsPath';
import { useTranslation } from 'react-i18next';
import { ModThumbnail } from '@/entities/mod';
import { AppModal } from '@/shared/ui/components/ui/AppModal';
import { getMemberCollections, isMemberDisabled } from '../utils/resolutionRequests';

type RadialProgressStyle = CSSProperties & {
  '--value': number;
  '--size': string;
  '--thickness': string;
};

function createRadialProgressStyle(value: number): RadialProgressStyle {
  return {
    '--value': value,
    '--size': '2.5rem',
    '--thickness': '3px',
  };
}

interface Props {
  groups: DupScanGroup[];
  gameId?: string;
  selections: Map<string, DuplicateSelection>;
  onSelectionChange: (groupId: string, action: DuplicateSelection) => void;
  memberContexts?: Map<string, DupMemberContext>;
  onInspectGroup?: (groupId: string) => void;
  onOpenFolder?: (folderPath: string) => void;
  disabled?: boolean;
}

const HARDLINK_PREFIX = 'hardlink:';

export default function DuplicateTable({
  groups,
  gameId = '',
  selections,
  onSelectionChange,
  memberContexts,
  onInspectGroup,
  onOpenFolder,
  disabled,
}: Props) {
  const { t } = useTranslation(['scanner']);
  const [scrollElement, setScrollElement] = useState<HTMLDivElement | null>(null);
  const [zoomedPreview, setZoomedPreview] = useState<{
    folderPath: string;
    displayName: string;
  } | null>(null);
  const setScrollRef = useCallback((element: HTMLDivElement | null) => {
    setScrollElement(element);
  }, []);
  const getItemKey = useCallback((index: number) => groups[index]?.groupId ?? index, [groups]);

  // eslint-disable-next-line react-hooks/incompatible-library
  const virtualizer = useVirtualizer({
    count: groups.length,
    getScrollElement: () => scrollElement,
    estimateSize: (index) => 112 + (groups[index]?.members.length ?? 1) * 86,
    getItemKey,
    overscan: 6,
    initialRect: { width: 0, height: 1_000 },
  });

  if (groups.length === 0) {
    return (
      <div className="flex flex-col items-center justify-center py-12 px-4 border-2 border-dashed border-base-300 rounded-xl bg-base-200/30">
        <Info className="w-12 h-12 text-base-content/20 mb-4" />
        <h3 className="text-lg font-semibold text-base-content/60">{t('scanner:table.empty')}</h3>
        <p className="text-sm text-base-content/40">{t('scanner:table.empty_desc')}</p>
      </div>
    );
  }

  const shouldVirtualize = groups.length > 25;
  const virtualItems = shouldVirtualize ? virtualizer.getVirtualItems() : [];
  const totalSize = shouldVirtualize ? virtualizer.getTotalSize() : 0;
  const paddingTop = shouldVirtualize && virtualItems.length > 0 ? virtualItems[0]!.start : 0;
  const paddingBottom =
    shouldVirtualize && virtualItems.length > 0
      ? Math.max(0, totalSize - virtualItems[virtualItems.length - 1]!.end)
      : 0;
  const renderedIndices = shouldVirtualize
    ? virtualItems.map((virtualRow) => virtualRow.index)
    : groups.map((_, index) => index);

  return (
    <div
      ref={setScrollRef}
      className="max-h-[70vh] overflow-auto rounded-xl border border-base-300 bg-base-100 shadow-sm"
    >
      <table
        className="table table-zebra w-full border-separate border-spacing-0"
        aria-label={t('scanner:report.title')}
      >
        <thead className="sticky top-0 z-10 bg-base-200/95 backdrop-blur-sm">
          <tr>
            <th className="w-16 text-center">{t('scanner:table.header.group')}</th>
            <th className="min-w-[16rem]">{t('scanner:table.header.members')}</th>
            <th className="min-w-[10rem]">{t('scanner:table.header.reason')}</th>
            <th className="min-w-[12rem]">{t('scanner:table.header.action')}</th>
          </tr>
        </thead>
        <tbody className="divide-y divide-base-300">
          {paddingTop > 0 && (
            <tr aria-hidden="true">
              <td colSpan={4} style={{ height: `${paddingTop}px`, padding: 0, border: 0 }} />
            </tr>
          )}
          {renderedIndices.map((index) => {
            const group = groups[index]!;
            const selectedAction = selections.get(group.groupId) ?? null;
            const isExactMatch = group.confidenceScore === 100;
            const selectValue =
              selectedAction?.type === 'Keep'
                ? selectedAction.targetPath
                : selectedAction?.type === 'Hardlink'
                  ? `${HARDLINK_PREFIX}${selectedAction.targetPath}`
                  : selectedAction?.type === 'Ignore'
                    ? 'ignore'
                    : 'pending';

            return (
              <tr
                key={group.groupId}
                data-index={index}
                ref={virtualizer.measureElement}
                className="hover:bg-base-200/30 transition-colors"
              >
                <td className="text-center">
                  <span className="badge badge-outline font-mono text-xs text-muted">
                    {index + 1}
                  </span>
                </td>

                <td>
                  <div className="flex flex-col gap-3">
                    {group.members.map((member, mIdx) => {
                      const isTarget =
                        (selectedAction?.type === 'Keep' || selectedAction?.type === 'Hardlink') &&
                        selectedAction.targetPath === member.folderPath;
                      const isOtherAffected =
                        (selectedAction?.type === 'Keep' || selectedAction?.type === 'Hardlink') &&
                        selectedAction.targetPath !== member.folderPath;
                      const memberDisabled = isMemberDisabled(member);
                      const collections = memberContexts
                        ? getMemberCollections(member, memberContexts)
                        : [];

                      return (
                        <div key={member.folderPath} className="flex items-stretch gap-2">
                          <button
                            type="button"
                            className="relative group/thumb shrink-0 self-center rounded-lg overflow-hidden border border-base-300 bg-base-200/40 cursor-zoom-in transition-colors hover:border-primary/50 focus-visible:outline focus-visible:outline-2 focus-visible:outline-primary"
                            onClick={() =>
                              setZoomedPreview({
                                folderPath: member.folderPath,
                                displayName: member.displayName,
                              })
                            }
                            title={t('scanner:table.zoom_preview')}
                            aria-label={`${t('scanner:table.zoom_preview')}: ${member.displayName}`}
                          >
                            <ModThumbnail
                              gameId={gameId}
                              folderPath={member.folderPath}
                              sizeClassName="size-14"
                            />
                            <span className="absolute bottom-1 right-1 rounded bg-base-100/85 p-0.5 text-base-content/75 opacity-0 transition-opacity group-hover/thumb:opacity-100">
                              <ZoomIn size={11} />
                            </span>
                          </button>

                          <div
                            role={!disabled ? 'button' : undefined}
                            tabIndex={!disabled ? 0 : undefined}
                            aria-label={
                              !disabled
                                ? t('scanner:table.keep_label', {
                                    id: String.fromCharCode(65 + mIdx),
                                    name: member.displayName,
                                  })
                                : undefined
                            }
                            onClick={() => {
                              if (!disabled) {
                                onSelectionChange(group.groupId, {
                                  type: 'Keep',
                                  targetPath: member.folderPath,
                                });
                              }
                            }}
                            onKeyDown={(event) => {
                              if (!disabled && (event.key === 'Enter' || event.key === ' ')) {
                                event.preventDefault();
                                onSelectionChange(group.groupId, {
                                  type: 'Keep',
                                  targetPath: member.folderPath,
                                });
                              }
                            }}
                            className={`flex-1 min-w-0 rounded-lg border p-3 transition-[background-color,border-color,opacity] duration-150 ${
                              !disabled
                                ? 'cursor-pointer hover:border-primary/50 focus-visible:outline focus-visible:outline-2 focus-visible:outline-primary focus-visible:outline-offset-2'
                                : ''
                            } ${
                              isTarget
                                ? selectedAction?.type === 'Hardlink'
                                  ? 'bg-info/10 border-info/40 ring-1 ring-info/25'
                                  : 'bg-primary/5 border-primary/30 ring-1 ring-primary/20'
                                : isOtherAffected
                                  ? selectedAction?.type === 'Hardlink'
                                    ? 'bg-info/5 border-info/20 opacity-85'
                                    : 'bg-error/5 border-error/20 opacity-60 grayscale-[0.5]'
                                  : 'bg-base-200/50 border-base-300'
                            }`}
                          >
                            <div className="flex items-start justify-between gap-2">
                              <div className="flex min-w-0 items-center gap-2">
                                <span className="badge badge-sm font-bold bg-base-content text-base-100">
                                  {String.fromCharCode(65 + mIdx)}
                                </span>
                                <div className="flex flex-col min-w-0">
                                  <div className="flex items-center gap-1.5 flex-wrap">
                                    <span
                                      className="font-medium text-sm truncate max-w-full"
                                      title={member.displayName}
                                    >
                                      {member.displayName}
                                    </span>
                                    <span
                                      className={`badge badge-xs ${
                                        memberDisabled ? 'badge-ghost' : 'badge-success/80'
                                      }`}
                                    >
                                      {memberDisabled
                                        ? t('scanner:table.member_disabled')
                                        : t('scanner:table.member_enabled')}
                                    </span>
                                    {collections.length > 0 && (
                                      <span
                                        className="badge badge-xs badge-primary/80 gap-0.5 max-w-36 truncate"
                                        title={t('scanner:table.in_collection', {
                                          names: collections.join(', '),
                                        })}
                                      >
                                        <Layers size={10} />
                                        {collections[0]}
                                        {collections.length > 1
                                          ? ` +${collections.length - 1}`
                                          : ''}
                                      </span>
                                    )}
                                  </div>
                                  <span
                                    className="text-[10px] text-base-content/50 font-mono truncate max-w-full"
                                    title={formatWindowsPath(member.folderPath)}
                                  >
                                    {formatWindowsPath(member.folderPath)}
                                  </span>
                                </div>
                              </div>
                              <div className="flex items-center gap-2 shrink-0">
                                <div className="flex flex-col items-end leading-tight">
                                  <span className="text-[10px] opacity-80 font-mono">
                                    {formatBytes(member.totalSizeBytes)}
                                  </span>
                                  <span className="text-[10px] opacity-55">
                                    {t('scanner:table.file_count', { count: member.fileCount })}
                                  </span>
                                </div>
                                {isTarget ? (
                                  <CheckCircle
                                    className="w-4 h-4 text-primary"
                                    data-testid="check-circle-icon"
                                  />
                                ) : selectedAction?.type === 'Hardlink' ? (
                                  <Link2 className="w-4 h-4 text-info" />
                                ) : selectedAction?.type === 'Keep' ? (
                                  <Trash2 className="w-4 h-4 text-error" data-testid="trash-icon" />
                                ) : null}
                              </div>
                            </div>
                          </div>

                          {onOpenFolder && (
                            <button
                              type="button"
                              className="btn btn-ghost btn-xs h-auto min-h-0 px-2 border border-base-300/60"
                              onClick={() => onOpenFolder(member.folderPath)}
                              title={t('scanner:table.open_folder')}
                              aria-label={`${t('scanner:table.open_folder')}: ${member.displayName}`}
                            >
                              <FolderOpen size={14} />
                            </button>
                          )}
                        </div>
                      );
                    })}
                  </div>
                </td>

                <td>
                  <div className="flex flex-col gap-2">
                    <div className="flex items-center gap-2">
                      <div
                        className="radial-progress text-primary bg-base-300 border-4 border-base-300"
                        style={createRadialProgressStyle(group.confidenceScore)}
                        role="progressbar"
                        aria-valuenow={group.confidenceScore}
                        aria-valuemin={0}
                        aria-valuemax={100}
                      >
                        <span className="text-xs font-medium tabular-nums">
                          {group.confidenceScore}%
                        </span>
                      </div>
                      <div className="flex flex-col">
                        <span className="text-xs font-medium text-base-content/60">
                          {t('scanner:table.confidence')}
                        </span>
                        <span
                          className={`text-xs font-medium ${
                            group.confidenceScore >= 100
                              ? 'text-success'
                              : group.confidenceScore >= 70
                                ? 'text-primary'
                                : 'text-warning'
                          }`}
                        >
                          {group.confidenceScore >= 100
                            ? t('scanner:optimizer.tabs.high')
                            : group.confidenceScore >= 70
                              ? t('scanner:optimizer.tabs.medium')
                              : t('scanner:optimizer.tabs.low')}
                        </span>
                      </div>
                    </div>

                    <div className="flex flex-wrap gap-1 mt-1">
                      {group.matchReason.split(',').map((reason, rIdx) => (
                        <span
                          key={rIdx}
                          className="badge badge-sm badge-ghost text-[10px] whitespace-nowrap"
                        >
                          {reason.trim()}
                        </span>
                      ))}
                    </div>

                    {group.isUnsafe && (
                      <div className="flex items-center gap-1 text-warning">
                        <AlertCircle size={12} />
                        <span className="text-xs font-medium">{t('scanner:table.unsafe')}</span>
                      </div>
                    )}

                    {onInspectGroup && (
                      <button
                        type="button"
                        className="btn btn-ghost btn-xs w-fit gap-1 px-2 text-xs text-base-content/75 hover:text-base-content"
                        onClick={() => onInspectGroup(group.groupId)}
                      >
                        <FileDiff size={13} />
                        {t('scanner:table.compare_files')}
                      </button>
                    )}
                  </div>
                </td>

                <td>
                  <div className="flex flex-col gap-2">
                    <div className="flex items-center gap-1.5">
                      <select
                        className={`select select-sm select-bordered w-full max-w-xs transition-colors ${
                          selectedAction?.type === 'Keep'
                            ? 'select-primary border-primary/50'
                            : selectedAction?.type === 'Hardlink'
                              ? 'select-info border-info/50'
                              : selectedAction?.type === 'Ignore'
                                ? 'select-warning border-warning/50'
                                : ''
                        }`}
                        value={selectValue}
                        onChange={(e) => {
                          const val = e.target.value;
                          if (val === 'pending') {
                            return;
                          }
                          if (val === 'clear') {
                            onSelectionChange(group.groupId, null);
                          } else if (val === 'ignore') {
                            onSelectionChange(group.groupId, { type: 'Ignore' });
                          } else if (val.startsWith(HARDLINK_PREFIX)) {
                            onSelectionChange(group.groupId, {
                              type: 'Hardlink',
                              targetPath: val.slice(HARDLINK_PREFIX.length),
                            });
                          } else {
                            onSelectionChange(group.groupId, { type: 'Keep', targetPath: val });
                          }
                        }}
                        disabled={disabled}
                        aria-label={t('scanner:table.header.action')}
                      >
                        <option value="pending" disabled>
                          {t('scanner:table.select_action')}
                        </option>
                        <optgroup label={t('scanner:table.keep_one')}>
                          {group.members.map((m, idx) => (
                            <option key={m.folderPath} value={m.folderPath}>
                              {t('scanner:table.keep_label', {
                                id: String.fromCharCode(65 + idx),
                                name: m.displayName,
                              })}
                            </option>
                          ))}
                        </optgroup>
                        {isExactMatch && (
                          <optgroup label={t('scanner:table.hardlink_group')}>
                            {group.members.map((m, idx) => (
                              <option
                                key={`hardlink-${m.folderPath}`}
                                value={`${HARDLINK_PREFIX}${m.folderPath}`}
                              >
                                {t('scanner:table.hardlink_label', {
                                  id: String.fromCharCode(65 + idx),
                                  name: m.displayName,
                                })}
                              </option>
                            ))}
                          </optgroup>
                        )}
                        <optgroup label={t('scanner:table.general')}>
                          <option value="ignore">{t('scanner:table.ignore')}</option>
                          {selectedAction && (
                            <option value="clear">{t('scanner:table.clear_action')}</option>
                          )}
                        </optgroup>
                      </select>

                      {selectedAction && !disabled && (
                        <button
                          type="button"
                          className="btn btn-ghost btn-sm btn-square shrink-0"
                          onClick={() => onSelectionChange(group.groupId, null)}
                          title={t('scanner:table.clear_action')}
                          aria-label={t('scanner:table.clear_action')}
                        >
                          <X size={14} />
                        </button>
                      )}
                    </div>

                    {!isExactMatch && (
                      <span className="text-[10px] text-warning flex items-center gap-1 px-1">
                        <AlertCircle size={10} />
                        {t('scanner:table.non_exact_warning')}
                      </span>
                    )}

                    {selectedAction?.type === 'Keep' && (
                      <span className="text-[10px] text-error flex items-center gap-1 px-1">
                        <Trash2 size={10} />
                        {t('scanner:table.will_delete', { count: group.members.length - 1 })}
                      </span>
                    )}

                    {selectedAction?.type === 'Hardlink' && (
                      <span className="text-[10px] text-info flex items-center gap-1 px-1">
                        <Link2 size={10} />
                        {t('scanner:table.will_hardlink', { count: group.members.length - 1 })}
                      </span>
                    )}
                  </div>
                </td>
              </tr>
            );
          })}
          {paddingBottom > 0 && (
            <tr aria-hidden="true">
              <td colSpan={4} style={{ height: `${paddingBottom}px`, padding: 0, border: 0 }} />
            </tr>
          )}
        </tbody>
      </table>

      <AppModal
        open={Boolean(zoomedPreview)}
        size="xs"
        portalTarget="body"
        title={zoomedPreview?.displayName ?? ''}
        ariaLabel={zoomedPreview?.displayName}
        onClose={() => setZoomedPreview(null)}
      >
        {zoomedPreview && (
          <div className="flex items-center justify-center rounded-lg bg-base-200 p-3">
            <ModThumbnail
              gameId={gameId}
              folderPath={zoomedPreview.folderPath}
              sizeClassName="size-64 sm:size-72"
            />
          </div>
        )}
      </AppModal>
    </div>
  );
}
