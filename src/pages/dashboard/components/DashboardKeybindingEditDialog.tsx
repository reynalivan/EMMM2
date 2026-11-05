import { useEffect, useMemo, useState } from 'react';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { Check, Keyboard, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { ActiveKeyBinding } from '@/entities/settings';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { publishQueryInvalidations } from '@/shared/lib/queryRefresh';
import { toast } from '@/shared/ui/toast';
import { AdvancedKeybindModal } from '@/widgets/mod-preview/components/AdvancedKeybindModal';
import { fieldsFromSections } from '@/widgets/mod-preview/hooks/iniEditorSnapshot';
import {
  buildKeyBindSections,
  getConflictingKeys,
  toFieldValueMap,
  toIniWritePayload,
  type KeyBindEditableField,
  type KeyBindSectionGroup,
} from '@/widgets/mod-preview/utils/previewPanelUtils';
import { validateKeyBinding } from '@/widgets/mod-preview/utils/keybindingValidator';
import { useWriteModIni } from '@/widgets/mod-preview/hooks/usePreviewData';

type EditableFieldName = 'key' | 'back';

function editorDocumentsQueryKey(gameId: string, folderPath: string) {
  return ['dashboard-keybinding-editor', gameId, folderPath] as const;
}

interface DashboardKeybindingInlineEditorProps {
  gameId: string;
  keybinding: ActiveKeyBinding;
  field: EditableFieldName;
  onClose: () => void;
}

type FieldMatch =
  | { status: 'found'; fields: KeyBindEditableField[] }
  | { status: 'missing' }
  | { status: 'ambiguous' };

function findKeybindingFields(
  sections: KeyBindSectionGroup[],
  keybinding: ActiveKeyBinding,
): FieldMatch {
  const candidates: KeyBindEditableField[][] = [];

  for (const group of sections) {
    for (const section of group.sections) {
      if (section.sectionName !== keybinding.section_name) continue;

      const keyFields = section.fields.filter((field) => field.label === 'key');
      const backFields = section.fields.filter((field) => field.label === 'back');
      const matchingKeys =
        keybinding.key === null
          ? keyFields.length === 0
            ? [null]
            : []
          : keyFields.filter((field) => field.value === keybinding.key);
      const matchingBacks =
        keybinding.back === null
          ? backFields.length === 0
            ? [null]
            : []
          : backFields.filter((field) => field.value === keybinding.back);

      for (const keyField of matchingKeys) {
        for (const backField of matchingBacks) {
          const fields = [keyField, backField].filter(
            (field): field is KeyBindEditableField => field !== null,
          );
          if (fields.length > 0) candidates.push(fields);
        }
      }
    }
  }

  const uniqueCandidates = new Map(
    candidates.map((fields) => [
      fields
        .map((field) => field.id)
        .sort()
        .join('\0'),
      fields,
    ]),
  );
  const matches = [...uniqueCandidates.values()];
  if (matches.length === 0) return { status: 'missing' };
  if (matches.length > 1) return { status: 'ambiguous' };
  return { status: 'found', fields: matches[0]! };
}

export function DashboardKeybindingInlineEditor({
  gameId,
  keybinding,
  field: fieldName,
  onClose,
}: DashboardKeybindingInlineEditorProps) {
  const { t } = useTranslation(['dashboard', 'preview', 'common']);
  const queryClient = useQueryClient();
  const writeModIni = useWriteModIni(gameId);
  const [draftByField, setDraftByField] = useState<Record<string, string>>({});
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const [captureFieldId, setCaptureFieldId] = useState<string | null>(null);
  const [saveError, setSaveError] = useState<string | null>(null);

  const documentsQuery = useQuery({
    queryKey: editorDocumentsQueryKey(gameId, keybinding.folder_path),
    queryFn: () => commands.readModIniDocuments(gameId, keybinding.folder_path),
    staleTime: 0,
  });
  const documents = useMemo(
    () =>
      (documentsQuery.data ?? []).map((entry) => ({
        fileName: entry.filename,
        document: entry.document,
      })),
    [documentsQuery.data],
  );
  const sections = useMemo(() => buildKeyBindSections(documents), [documents]);
  const allFields = useMemo(() => fieldsFromSections(sections), [sections]);
  const match = useMemo(() => findKeybindingFields(sections, keybinding), [keybinding, sections]);
  const fields = useMemo(
    () =>
      match.status === 'found' ? match.fields.filter((entry) => entry.label === fieldName) : [],
    [fieldName, match],
  );
  const initialValues = useMemo(() => toFieldValueMap(fields), [fields]);
  const allInitialValues = useMemo(() => toFieldValueMap(allFields), [allFields]);
  const conflictDraft = useMemo(
    () => ({ ...allInitialValues, ...draftByField }),
    [allInitialValues, draftByField],
  );
  const conflictingKeys = useMemo(
    () => getConflictingKeys(sections, conflictDraft),
    [conflictDraft, sections],
  );
  const hasChanges = fields.some(
    (field) =>
      (draftByField[field.id] ?? initialValues[field.id] ?? '') !== initialValues[field.id],
  );

  function requestClose() {
    if (!writeModIni.isPending) onClose();
  }

  useEffect(() => {
    if (match.status !== 'found') return;
    setDraftByField(toFieldValueMap(match.fields));
    setFieldErrors({});
    setSaveError(null);
  }, [match]);

  const handleFieldChange = (field: KeyBindEditableField, value: string) => {
    const nextValue = value.toUpperCase();
    setDraftByField((current) => ({ ...current, [field.id]: nextValue }));
    const error = validateKeyBinding(nextValue);
    setFieldErrors((current) => {
      if (!error && !current[field.id]) return current;
      const next = { ...current };
      if (error) next[field.id] = error;
      else delete next[field.id];
      return next;
    });
    setSaveError(null);
  };

  const handleSave = async () => {
    if (match.status !== 'found' || fields.length !== 1 || !hasChanges || writeModIni.isPending)
      return;
    const payload = toIniWritePayload(fields, draftByField, initialValues);
    setFieldErrors(payload.fieldErrors);
    if (Object.keys(payload.fieldErrors).length > 0) return;

    const updates = Object.entries(payload.updatesByFile);
    const fileName = fields[0]?.fileName;
    const expectedSourceHash = fields[0]?.sourceHash;
    if (updates.length !== 1 || !fileName || !expectedSourceHash) {
      setSaveError(t('keys.edit_unavailable'));
      return;
    }

    try {
      await writeModIni.mutateAsync({
        folderPath: keybinding.folder_path,
        fileName,
        expectedSourceHash,
        lineUpdates: updates[0]![1],
      });
      await publishQueryInvalidations(
        queryClient,
        [['active-keybindings', gameId], editorDocumentsQueryKey(gameId, keybinding.folder_path)],
        'active',
      );
      toast.success(t('preview:ini_editor.saved'));
      onClose();
    } catch (error) {
      setSaveError(t('keys.edit_failed', { error: formatAppError(error) }));
      void publishQueryInvalidations(queryClient, [['active-keybindings', gameId]], 'active');
    }
  };

  return (
    <div
      className="flex min-w-0 flex-wrap items-center gap-1"
      onClick={(event) => event.stopPropagation()}
    >
      {documentsQuery.isFetching ? (
        <span role="status" className="text-[11px] text-base-content/55">
          {t('keys.edit_loading')}
        </span>
      ) : documentsQuery.isError ? (
        <span role="alert" className="text-[11px] text-error">
          {t('keys.edit_failed', { error: formatAppError(documentsQuery.error) })}
        </span>
      ) : match.status === 'ambiguous' ? (
        <span role="alert" className="text-[11px] text-warning">
          {t('keys.edit_ambiguous')}
        </span>
      ) : match.status === 'missing' || fields.length !== 1 ? (
        <span role="alert" className="text-[11px] text-base-content/65">
          {sections.length === 0 ? t('keys.edit_not_supported') : t('keys.edit_missing')}
        </span>
      ) : (
        <>
          {fields.map((editableField) => {
            const value = draftByField[editableField.id] ?? initialValues[editableField.id] ?? '';
            const isConflicting =
              editableField.label === 'key' && conflictingKeys.has(editableField.sectionName);
            return (
              <div key={editableField.id} className="flex min-w-0 items-center gap-1">
                <input
                  id={`dashboard-keybinding-${editableField.id}`}
                  autoFocus
                  aria-label={t(
                    editableField.label === 'key' ? 'keys.table_key' : 'keys.table_back',
                  )}
                  value={value}
                  onChange={(event) => handleFieldChange(editableField, event.target.value)}
                  onDoubleClick={() => setCaptureFieldId(editableField.id)}
                  disabled={writeModIni.isPending}
                  className={`input input-xs h-7 min-w-0 flex-1 px-2 font-mono uppercase ${fieldErrors[editableField.id] ? 'input-error' : ''}`}
                  aria-invalid={Boolean(fieldErrors[editableField.id])}
                />
                <button
                  type="button"
                  className="btn btn-ghost btn-xs btn-square shrink-0"
                  onClick={() => setCaptureFieldId(editableField.id)}
                  disabled={writeModIni.isPending}
                  aria-label={t('preview:ini_editor.key_capture')}
                  title={t('preview:ini_editor.key_capture')}
                >
                  <Keyboard size={14} />
                </button>
                <button
                  type="button"
                  className="btn btn-ghost btn-xs btn-square shrink-0"
                  onClick={() => void handleSave()}
                  disabled={
                    !hasChanges ||
                    writeModIni.isPending ||
                    documentsQuery.isFetching ||
                    Object.keys(fieldErrors).length > 0
                  }
                  aria-label={t('common:actions.save')}
                  title={t('common:actions.save')}
                >
                  {writeModIni.isPending ? (
                    <span className="loading loading-spinner loading-xs" />
                  ) : (
                    <Check size={14} />
                  )}
                </button>
                <button
                  type="button"
                  className="btn btn-ghost btn-xs btn-square shrink-0"
                  onClick={requestClose}
                  disabled={writeModIni.isPending}
                  aria-label={t('common:actions.cancel')}
                  title={t('common:actions.cancel')}
                >
                  <X size={14} />
                </button>
                {fieldErrors[editableField.id] && (
                  <span className="sr-only">{fieldErrors[editableField.id]}</span>
                )}
                {isConflicting && (
                  <span className="sr-only">{t('preview:ini_editor.conflict_warning')}</span>
                )}
              </div>
            );
          })}
          {(saveError || fields.some((editableField) => fieldErrors[editableField.id])) && (
            <span role="alert" className="text-[11px] text-error">
              {saveError ??
                fields
                  .map((editableField) => fieldErrors[editableField.id])
                  .filter(Boolean)
                  .join(', ')}
            </span>
          )}
          {fields.some(
            (editableField) =>
              editableField.label === 'key' && conflictingKeys.has(editableField.sectionName),
          ) && (
            <span role="status" className="text-[11px] text-warning">
              {t('preview:ini_editor.conflict_warning')}
            </span>
          )}
        </>
      )}
      {(documentsQuery.isFetching ||
        documentsQuery.isError ||
        match.status !== 'found' ||
        fields.length !== 1) && (
        <button
          type="button"
          className="btn btn-ghost btn-xs btn-square shrink-0"
          onClick={requestClose}
          aria-label={t('common:actions.cancel')}
          title={t('common:actions.cancel')}
        >
          <X size={13} />
        </button>
      )}
      {captureFieldId && match.status === 'found' && (
        <AdvancedKeybindModal
          isOpen
          initialValue={draftByField[captureFieldId] ?? ''}
          objectName={keybinding.mod_name}
          folderName={keybinding.section_name}
          onClose={() => setCaptureFieldId(null)}
          onApply={(value) => {
            const field = fields.find((entry) => entry.id === captureFieldId);
            if (field) handleFieldChange(field, value);
            setCaptureFieldId(null);
          }}
        />
      )}
    </div>
  );
}
