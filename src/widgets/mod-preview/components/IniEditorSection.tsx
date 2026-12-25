import {
  ChevronDown,
  ChevronUp,
  Code2,
  Edit2,
  ExternalLink,
  History,
  Keyboard,
  Loader2,
  TriangleAlert,
} from 'lucide-react';
import { type ReactNode, useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { formatBackHintText } from '@/shared/lib/formatKeyToken';
import { formatKeybindDisplay } from '@/shared/lib/keybindLabels';
import { formatControlSectionLabel, normalizeKeySignature } from '@/shared/lib/keybindingDisplay';
import { toast } from '@/shared/ui/toast';
import { commands, type IniHighlightTokenDto } from '../../../shared/api/tauri/bindings';
import { formatAppError } from '../../../shared/lib/appError';
import { canonicalizeKeyBinding, type KeyBindSectionGroup } from '../utils/previewPanelUtils';
import { AdvancedKeybindModal } from '@/shared/ui/keybind';
import { IniBackupDiffModal } from './ini-editor/IniBackupDiffModal';
import { IniBackupsPanel } from './ini-editor/IniBackupsPanel';
import { IniFieldRow } from './ini-editor/IniFieldRow';
import { useIniBackups } from './ini-editor/useIniBackups';

const KEYBIND_VISIBLE_LIMIT = 6;
const utf8Encoder = new TextEncoder();
const utf8Decoder = new TextDecoder('utf-8', { fatal: false });

const INI_HIGHLIGHT_CLASSES: Record<IniHighlightTokenDto['kind'], string> = {
  comment: 'italic text-base-content/45',
  section: 'font-semibold text-primary',
  keyword: 'font-medium text-secondary',
  variable: 'text-info',
  string: 'text-success',
  number: 'text-warning',
  operator: 'text-base-content/60',
};

function renderHighlightedIniNodes(source: string, tokens: IniHighlightTokenDto[]): ReactNode[] {
  if (tokens.length === 0) {
    return [source];
  }
  const bytes = utf8Encoder.encode(source);
  const nodes: ReactNode[] = [];
  let cursor = 0;

  for (let i = 0; i < tokens.length; i += 1) {
    const token = tokens[i];
    const start = Math.max(cursor, Math.min(token.start, bytes.length));
    const end = Math.max(start, Math.min(token.end, bytes.length));
    if (start > cursor) {
      nodes.push(utf8Decoder.decode(bytes.subarray(cursor, start)));
    }
    if (end > start) {
      const text = utf8Decoder.decode(bytes.subarray(start, end));
      nodes.push(
        <span key={`${start}-${end}-${i}`} className={INI_HIGHLIGHT_CLASSES[token.kind]}>
          {text}
        </span>,
      );
      cursor = end;
    }
  }

  if (cursor < bytes.length) {
    nodes.push(utf8Decoder.decode(bytes.subarray(cursor)));
  }
  return nodes;
}

interface IniEditorSectionProps {
  activePath: string | null;
  activeGameId: string | null;
  activeObjectName?: string;
  selectedFolderName?: string;
  sections: KeyBindSectionGroup[];
  rawFallbackFiles?: string[];
  openSectionIds: Set<string>;
  draftByField: Record<string, string>;
  fieldErrors: Record<string, string>;
  conflictingKeys: Set<string>;
  crossModConflicts?: Map<string, string[]>;
  editorDirty: boolean;
  isSaving: boolean;
  canEdit?: boolean;
  onToggleSection: (sectionId: string) => void;
  onFieldChange: (fieldId: string, value: string) => void;
  onSave: () => Promise<boolean | void> | void;
  onDiscard: () => void;
  onBackupRestored?: () => void;
}

export default function IniEditorSection({
  activePath,
  activeGameId,
  activeObjectName,
  selectedFolderName,
  sections,
  rawFallbackFiles = [],
  openSectionIds,
  draftByField,
  fieldErrors,
  conflictingKeys,
  crossModConflicts,
  editorDirty,
  isSaving,
  canEdit = true,
  onToggleSection,
  onFieldChange,
  onSave,
  onDiscard,
  onBackupRestored,
}: IniEditorSectionProps) {
  const { t } = useTranslation(['preview', 'common']);
  const [isEditing, setIsEditing] = useState(false);
  const [expandedFileIds, setExpandedFileIds] = useState<Set<string>>(() => new Set());
  const [advancedKeybindFieldId, setAdvancedKeybindFieldId] = useState<string | null>(null);
  const [rawPreviewFile, setRawPreviewFile] = useState<string | null>(null);
  const [rawPreviewState, setRawPreviewState] = useState<{
    key: string;
    source: string;
    tokens: IniHighlightTokenDto[];
  } | null>(null);
  const [rawPreviewError, setRawPreviewError] = useState<string | null>(null);
  const [isLoadingRawPreview, setIsLoadingRawPreview] = useState(false);
  const backups = useIniBackups(activeGameId, activePath, onBackupRestored);
  const shouldStickToolbar = isEditing || editorDirty;
  const editorDirtyRef = useRef(editorDirty);
  const rawPreviewRequestKey =
    rawPreviewFile && activeGameId && activePath
      ? `${activeGameId}::${activePath}::${rawPreviewFile}`
      : null;

  useEffect(() => {
    editorDirtyRef.current = editorDirty;
  }, [editorDirty]);

  useEffect(() => {
    setExpandedFileIds(new Set());
    setAdvancedKeybindFieldId(null);
    setRawPreviewFile(null);
    setRawPreviewState(null);
    setRawPreviewError(null);
    setIsLoadingRawPreview(false);
    if (!editorDirtyRef.current) {
      setIsEditing(false);
    }
  }, [activePath, activeGameId]);

  useEffect(() => {
    if (!rawPreviewRequestKey || !activeGameId || !activePath || !rawPreviewFile) {
      return;
    }
    let cancelled = false;
    setIsLoadingRawPreview(true);
    setRawPreviewError(null);

    void commands
      .getIniSyntaxHighlights(activeGameId, activePath, rawPreviewFile)
      .then(([source, tokens]) => {
        if (cancelled) return;
        setRawPreviewState({ key: rawPreviewRequestKey, source, tokens });
      })
      .catch((error) => {
        if (cancelled) return;
        setRawPreviewState(null);
        setRawPreviewError(formatAppError(error));
      })
      .finally(() => {
        if (!cancelled) {
          setIsLoadingRawPreview(false);
        }
      });

    return () => {
      cancelled = true;
    };
  }, [activeGameId, activePath, rawPreviewFile, rawPreviewRequestKey]);

  const highlightedNodes = useMemo(() => {
    if (!rawPreviewState || rawPreviewState.key !== rawPreviewRequestKey) {
      return null;
    }
    return renderHighlightedIniNodes(rawPreviewState.source, rawPreviewState.tokens);
  }, [rawPreviewRequestKey, rawPreviewState]);

  const toggleRawPreview = (fileName: string) => {
    setRawPreviewError(null);
    setRawPreviewFile((prev) => (prev === fileName ? null : fileName));
  };

  const toggleFileExpand = (fileId: string) => {
    setExpandedFileIds((prev) => {
      const next = new Set(prev);
      if (next.has(fileId)) {
        next.delete(fileId);
      } else {
        next.add(fileId);
      }
      return next;
    });
  };

  useEffect(() => {
    if (!canEdit && isEditing) {
      setIsEditing(false);
    }
  }, [canEdit, isEditing]);

  const openInExternalEditor = (fileName: string) => {
    if (!activeGameId || !activePath || !canEdit) return;
    void commands.openIniInEditor(activeGameId, activePath, fileName).catch((error) => {
      toast.error(t('preview:errors.open_location_failed', { error: formatAppError(error) }));
    });
  };

  return (
    <div className="relative mb-3 border-t border-base-content/8 pt-3">
      <div
        className={`${
          shouldStickToolbar
            ? 'sticky top-[calc(var(--workspace-topbar-height)+var(--preview-header-height))] z-10 -mx-4 bg-base-100 px-4'
            : 'bg-transparent'
        } mb-2 flex items-center justify-between py-0.5`}
      >
        <h3 className="flex items-center gap-1.5 text-xs font-semibold text-base-content/80">
          <Keyboard size={13} className="text-base-content/65" aria-hidden="true" />
          {t('preview:ini_editor.title')}
        </h3>
        <div className="flex items-center gap-2">
          {!isEditing ? (
            <button
              className="btn btn-ghost btn-xs"
              onClick={() => setIsEditing(true)}
              title={t('preview:ini_editor.edit_keybinds')}
              disabled={!canEdit}
            >
              <Edit2 size={13} />
              {t('preview:actions.edit')}
            </button>
          ) : !editorDirty && !isSaving ? (
            <button
              className="btn btn-ghost btn-xs text-base-content/70"
              onClick={() => setIsEditing(false)}
              title={t('preview:ini_editor.close_edit')}
            >
              {t('preview:actions.close')}
            </button>
          ) : null}
          {(editorDirty || isSaving) && (
            <>
              <button
                className="btn btn-ghost btn-xs text-error"
                disabled={isSaving || !canEdit}
                onClick={() => {
                  onDiscard();
                  setIsEditing(false);
                }}
                title={t('preview:ini_editor.revert_changes')}
              >
                {t('preview:actions.revert')}
              </button>
              <button
                className="btn btn-primary btn-xs"
                disabled={isSaving || !canEdit || Object.keys(fieldErrors).length > 0}
                onClick={async () => {
                  const saved = await onSave();
                  if (saved !== false) {
                    setIsEditing(false);
                  }
                }}
                title={t('preview:ini_editor.save_changes')}
              >
                {t('preview:actions.save')}
              </button>
            </>
          )}
        </div>
      </div>

      <div className="space-y-2">
        {rawFallbackFiles.length > 0 && (
          <div
            data-testid="ini-raw-fallback-notice"
            className="space-y-2 rounded-md border border-warning/30 bg-warning/10 px-2.5 py-1.5 text-xs text-base-content/85"
          >
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex min-w-0 items-center gap-1.5">
                <TriangleAlert size={13} className="shrink-0 text-warning" />
                <span className="truncate">{t('preview:ini_editor.raw_fallback_notice')}</span>
              </div>
              <div className="flex flex-wrap items-center gap-1.5">
                {rawFallbackFiles.map((fileName) => {
                  const isPreviewOpen = rawPreviewFile === fileName;
                  return (
                    <div key={fileName} className="flex items-center gap-1">
                      <button
                        type="button"
                        aria-expanded={isPreviewOpen}
                        aria-label={
                          isPreviewOpen
                            ? t('preview:ini_editor.hide_raw_preview', {
                                file: fileName,
                                defaultValue: 'Hide preview for {{file}}',
                              })
                            : t('preview:ini_editor.show_raw_preview', {
                                file: fileName,
                                defaultValue: 'Preview {{file}}',
                              })
                        }
                        className={`btn btn-ghost btn-xs h-6 min-h-0 gap-1 border px-2 text-[11px] ${
                          isPreviewOpen
                            ? 'border-primary/40 bg-primary/10 text-primary'
                            : 'border-base-content/15'
                        }`}
                        onClick={() => toggleRawPreview(fileName)}
                        disabled={!activeGameId || !activePath}
                      >
                        <Code2 size={11} />
                        <span>
                          {isPreviewOpen
                            ? t('preview:actions.close')
                            : t('preview:ini_editor.raw_preview_label', {
                                defaultValue: 'Preview',
                              })}
                        </span>
                      </button>
                      <button
                        type="button"
                        aria-label={fileName}
                        className="btn btn-ghost btn-xs h-6 min-h-0 gap-1 border border-base-content/15 px-2 text-[11px]"
                        onClick={() => openInExternalEditor(fileName)}
                        disabled={!canEdit || !activeGameId || !activePath}
                      >
                        <ExternalLink size={11} />
                        <span>
                          {rawFallbackFiles.length === 1
                            ? t('preview:ini_editor.open_raw_fallback_editor', { file: fileName })
                            : fileName}
                        </span>
                      </button>
                    </div>
                  );
                })}
              </div>
            </div>
            {rawPreviewFile && rawFallbackFiles.includes(rawPreviewFile) && (
              <div
                data-testid="ini-raw-highlight-preview"
                className="max-h-64 overflow-auto rounded border border-base-content/10 bg-base-100/90 p-2 font-mono text-[11px] leading-relaxed"
              >
                {isLoadingRawPreview ? (
                  <div className="flex items-center gap-1.5 text-base-content/60">
                    <Loader2 size={12} className="animate-spin" aria-hidden="true" />
                    <span>{t('common:status.loading', { defaultValue: 'Loading...' })}</span>
                  </div>
                ) : rawPreviewError ? (
                  <div className="text-error">{rawPreviewError}</div>
                ) : (
                  <pre className="m-0 whitespace-pre">
                    <code>{highlightedNodes}</code>
                  </pre>
                )}
              </div>
            )}
          </div>
        )}

        {sections.length === 0 && rawFallbackFiles.length === 0 && (
          <div className="text-xs text-base-content/50">{t('preview:ini_editor.no_sections')}</div>
        )}

        {sections.map((fileGroup) => {
          const isOpen = openSectionIds.has(fileGroup.id);
          const fields = fileGroup.sections.flatMap((section) => section.fields);
          const bindingCount = fields.filter(
            (field) => field.label === 'key' || field.label === 'back',
          ).length;
          const changedCount = editorDirty
            ? fields.filter((field) => (draftByField[field.id] ?? field.value) !== field.value)
                .length
            : 0;
          return (
            <div
              key={fileGroup.id}
              className="overflow-hidden rounded-md border border-base-content/10"
            >
              <div className="flex w-full items-center bg-base-200/35 px-3 py-2">
                <button
                  type="button"
                  className="group flex min-w-0 flex-1 items-center justify-between text-left"
                  onClick={() => onToggleSection(fileGroup.id)}
                  aria-expanded={isOpen}
                >
                  <span className="mr-2 truncate text-sm font-semibold text-base-content/90 transition-colors group-hover:text-primary">
                    {fileGroup.fileName}
                  </span>
                  <div className="ml-2 flex shrink-0 items-center gap-1.5 pr-2 text-xs text-base-content/65">
                    <span>{t('preview:ini_editor.binding_count', { count: bindingCount })}</span>
                    {changedCount > 0 && (
                      <span className="rounded bg-primary/10 px-1 py-0.5 text-primary">
                        {t('preview:ini_editor.unsaved_count', { count: changedCount })}
                      </span>
                    )}
                    {isOpen ? <ChevronUp size={14} /> : <ChevronDown size={14} />}
                  </div>
                </button>
                {(isEditing || backups.backupFile === fileGroup.fileName) && (
                  <button
                    type="button"
                    className={`btn btn-ghost btn-xs ml-1 shrink-0 px-1 hover:bg-base-content/10 ${
                      backups.backupFile === fileGroup.fileName ? 'text-primary' : ''
                    }`}
                    title={t('preview:ini_editor.backups_toggle')}
                    aria-label={t('preview:ini_editor.backups_toggle')}
                    onClick={() => void backups.handleToggleBackups(fileGroup.fileName)}
                    disabled={!canEdit || !activeGameId || !activePath}
                  >
                    <History size={12} className="opacity-75" />
                  </button>
                )}
                <button
                  type="button"
                  className="btn btn-ghost btn-xs ml-1 shrink-0 px-1 hover:bg-base-content/10"
                  title={t('preview:ini_editor.open_in_editor')}
                  aria-label={t('preview:ini_editor.open_in_editor')}
                  onClick={() => openInExternalEditor(fileGroup.fileName)}
                  disabled={!canEdit || !activeGameId}
                >
                  <ExternalLink size={12} className="opacity-70" />
                </button>
              </div>

              {backups.backupFile === fileGroup.fileName && (
                <IniBackupsPanel
                  fileName={fileGroup.fileName}
                  entries={backups.backupEntries}
                  isLoading={backups.isLoadingBackups}
                  diffingGen={backups.diffingGen}
                  restoringGen={backups.restoringGen}
                  onOpenDiff={(name, entry) => void backups.handleOpenDiff(name, entry)}
                  onRestore={(name, entry) => {
                    if (
                      editorDirty &&
                      !window.confirm(
                        t(
                          'preview:ini_editor.discard_unsaved_confirm',
                          'You have unsaved INI changes. Restore backup and discard your draft?',
                        ),
                      )
                    ) {
                      return;
                    }
                    const liveHash =
                      fileGroup.sections
                        .flatMap((section) => section.fields)
                        .find((field) => field.sourceHash)?.sourceHash ?? null;
                    void backups.handleRestoreBackup(name, entry, liveHash);
                  }}
                />
              )}

              {isOpen && (
                <div className="flex flex-col">
                  {(expandedFileIds.has(fileGroup.id)
                    ? fileGroup.sections
                    : fileGroup.sections.slice(0, KEYBIND_VISIBLE_LIMIT)
                  ).map((section, idx) => {
                    const keyFields = section.fields.filter(
                      (f) => f.label === 'key' || f.label === 'back',
                    );
                    const metaFields = section.fields.filter(
                      (f) => f.label !== 'key' && f.label !== 'back',
                    );
                    const primaryField = keyFields.find((f) => f.label === 'key') ?? null;
                    const backField = keyFields.find((f) => f.label === 'back') ?? null;
                    const canCompactReadOnly =
                      !isEditing &&
                      keyFields.length <= 2 &&
                      (primaryField !== null || backField !== null) &&
                      keyFields.filter((f) => f.label === 'key').length <= 1 &&
                      keyFields.filter((f) => f.label === 'back').length <= 1;
                    const humanSectionLabel = formatControlSectionLabel(section.sectionName);
                    if (canCompactReadOnly) {
                      const primaryVal = primaryField
                        ? (draftByField[primaryField.id] ?? primaryField.value)
                        : '';
                      const backVal = backField
                        ? (draftByField[backField.id] ?? backField.value)
                        : '';
                      const primaryInfo = primaryVal ? formatKeybindDisplay(primaryVal) : null;
                      const primaryDisplay = primaryInfo?.display ?? '';
                      const backHint = backVal
                        ? primaryVal
                          ? formatBackHintText(primaryVal, backVal)
                          : formatKeybindDisplay(backVal).display
                        : null;
                      const primaryFieldId = primaryField?.id ?? backField?.id ?? null;
                      const primaryLocalConflict = primaryVal
                        ? conflictingKeys.has(canonicalizeKeyBinding(primaryVal))
                        : false;
                      const primaryCrossOwners = primaryVal
                        ? (crossModConflicts?.get(normalizeKeySignature(primaryVal) ?? '') ?? [])
                        : [];
                      const conflictTip = primaryLocalConflict
                        ? primaryCrossOwners.length > 0
                          ? `${t('preview:ini_editor.conflict_tooltip')} · ${t(
                              'preview:ini_editor.cross_mod_conflict_tooltip',
                              { owners: primaryCrossOwners.join(', ') },
                            )}`
                          : t('preview:ini_editor.conflict_tooltip')
                        : primaryCrossOwners.length > 0
                          ? t('preview:ini_editor.cross_mod_conflict_tooltip', {
                              owners: primaryCrossOwners.join(', '),
                            })
                          : null;
                      return (
                        <div
                          key={`${fileGroup.id}-${section.sectionName}-${idx}`}
                          className={`flex flex-nowrap items-center justify-between gap-2 px-3 py-1.5 ${idx > 0 ? 'border-t border-base-content/10' : ''}`}
                        >
                          <span
                            className="min-w-0 truncate text-xs font-medium text-base-content/85"
                            title={section.sectionName}
                          >
                            {humanSectionLabel}
                          </span>
                          <div className="flex shrink-0 flex-nowrap items-center gap-1 whitespace-nowrap">
                            {primaryField && primaryVal && (
                              <button
                                type="button"
                                disabled={!canEdit || !primaryFieldId}
                                title={
                                  conflictTip
                                    ? `${primaryVal} — ${conflictTip}`
                                    : canEdit
                                      ? `${t('preview:ini_editor.auto_detect')} (${primaryVal})`
                                      : primaryVal
                                }
                                onClick={() =>
                                  primaryFieldId && setAdvancedKeybindFieldId(primaryFieldId)
                                }
                                className="inline-flex items-center rounded hover:opacity-85 disabled:cursor-default"
                              >
                                <kbd className="kbd kbd-xs border-base-content/15 bg-base-100/70 font-mono font-semibold text-base-content/85 shadow-none">
                                  {primaryDisplay || primaryVal}
                                </kbd>
                              </button>
                            )}
                            {backField && backHint && (
                              <button
                                type="button"
                                disabled={!canEdit}
                                title={backVal}
                                onClick={() => setAdvancedKeybindFieldId(backField.id)}
                                className={
                                  primaryField && primaryVal
                                    ? 'font-mono text-[11px] text-base-content/50 hover:text-base-content/80 disabled:cursor-default'
                                    : 'kbd kbd-xs border-base-content/15 bg-base-100/70 font-mono text-base-content/75 shadow-none disabled:cursor-default'
                                }
                              >
                                {primaryField && primaryVal ? `/ ${backHint}` : backHint}
                              </button>
                            )}
                            {conflictTip && (
                              <div className="tooltip tooltip-left" data-tip={conflictTip}>
                                <TriangleAlert
                                  size={12}
                                  className="shrink-0 text-base-content/40"
                                />
                              </div>
                            )}
                          </div>
                        </div>
                      );
                    }
                    return (
                      <div
                        key={`${fileGroup.id}-${section.sectionName}-${idx}`}
                        className={`space-y-2 px-3 py-2.5 ${idx > 0 ? 'border-t border-base-content/10' : ''}`}
                      >
                        <div
                          className="mb-1.5 text-xs font-semibold text-base-content/70"
                          title={section.sectionName}
                        >
                          {humanSectionLabel}
                        </div>
                        <div className="flex flex-col gap-2">
                          {keyFields.map((field) => (
                            <IniFieldRow
                              key={field.id}
                              field={field}
                              isEditing={isEditing}
                              canEdit={canEdit}
                              currentValue={draftByField[field.id] ?? field.value}
                              errorMessage={fieldErrors[field.id]}
                              conflictingKeys={conflictingKeys}
                              crossModConflicts={crossModConflicts}
                              onFieldChange={onFieldChange}
                              onOpenAdvancedKeybind={setAdvancedKeybindFieldId}
                            />
                          ))}
                          {isEditing && metaFields.length > 0 && (
                            <div className="flex flex-wrap items-center gap-1 mt-0 pt-0">
                              {metaFields.map((field) => (
                                <div
                                  key={field.id}
                                  className="flex items-center rounded-sm border border-base-content/5 bg-base-300/30 px-1.5 py-1 font-mono text-xs leading-tight text-base-content/70"
                                >
                                  <span className="text-muted mr-1">{field.label}:</span>
                                  <span className="break-all font-medium text-base-content/80">
                                    {field.value}
                                  </span>
                                </div>
                              ))}
                            </div>
                          )}
                        </div>
                      </div>
                    );
                  })}
                  {fileGroup.sections.length > KEYBIND_VISIBLE_LIMIT && (
                    <button
                      type="button"
                      className="btn btn-ghost btn-xs w-full rounded-none border-t border-base-content/10 text-base-content/65 hover:text-base-content"
                      onClick={() => toggleFileExpand(fileGroup.id)}
                    >
                      {expandedFileIds.has(fileGroup.id)
                        ? 'Show less'
                        : `+ View ${fileGroup.sections.length - KEYBIND_VISIBLE_LIMIT} more`}
                    </button>
                  )}
                </div>
              )}
            </div>
          );
        })}
      </div>

      {advancedKeybindFieldId && (
        <AdvancedKeybindModal
          isOpen={true}
          initialValue={
            draftByField[advancedKeybindFieldId] ??
            sections
              .flatMap((fileGroup) => fileGroup.sections)
              .flatMap((section) => section.fields)
              .find((field) => field.id === advancedKeybindFieldId)?.value ??
            ''
          }
          objectName={activeObjectName}
          folderName={selectedFolderName}
          onClose={() => setAdvancedKeybindFieldId(null)}
          onApply={(keyStr) => {
            onFieldChange(advancedKeybindFieldId, keyStr);
            setAdvancedKeybindFieldId(null);
          }}
        />
      )}

      {backups.activeDiff && (
        <IniBackupDiffModal
          activeDiff={backups.activeDiff}
          restoringGen={backups.restoringGen}
          onClose={() => backups.setActiveDiff(null)}
          onRestore={(name, entry, liveHash) =>
            void backups.handleRestoreBackup(name, entry, liveHash)
          }
        />
      )}
    </div>
  );
}
