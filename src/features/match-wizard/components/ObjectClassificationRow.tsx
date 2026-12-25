import { useState } from 'react';
import { X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type {
  CanonicalClassificationCatalogEntry,
  GameSchema,
  ObjectClassificationPreviewItem,
} from '../../../shared/api/tauri/bindings.gen';
import { formatWindowsPath } from '@/shared/lib/windowsPath';
import { confidenceDotClass, confidenceTextClass } from '../utils/importBatchDisplay';
import { CanonicalObjectCombobox } from './CanonicalObjectCombobox';
import { ManualClassificationFields } from './ManualClassificationFields';
import { metadataChips, type Draft } from './objectClassificationModel';

interface ObjectClassificationRowProps {
  item: ObjectClassificationPreviewItem;
  draft: Draft | undefined;
  catalog: CanonicalClassificationCatalogEntry[];
  catalogByKey: Map<string, CanonicalClassificationCatalogEntry>;
  schema: GameSchema | null;
  busy: boolean;
  canIgnore: boolean;
  categoryLabel: (category: string) => string;
  onUpdateDraft: (objectId: string, update: (current: Draft) => Draft) => void;
  onIgnore: (objectId: string) => void;
}

export function ObjectClassificationRow({
  item,
  draft,
  catalog,
  catalogByKey,
  schema,
  busy,
  canIgnore,
  categoryLabel,
  onUpdateDraft,
  onIgnore,
}: ObjectClassificationRowProps) {
  const { t } = useTranslation(['match_wizard']);
  const [showEvidence, setShowEvidence] = useState(false);
  const selectedEntry = draft?.canonicalEntryKey
    ? catalogByKey.get(draft.canonicalEntryKey)
    : undefined;
  const selectedSuggestion = item.canonicalSuggestions.find(
    (suggestion) => suggestion.entryKey === selectedEntry?.entryKey,
  );
  const canSelect = draft?.mode === 'manual' || selectedEntry !== undefined;
  const chipSummary = selectedEntry
    ? [
        categoryLabel(selectedEntry.category),
        ...metadataChips(selectedEntry, schema).map((chip) => `${chip.label}: ${chip.value}`),
      ].join(' · ')
    : '';
  const hasEvidence = Boolean(selectedSuggestion && selectedSuggestion.evidence.length > 0);

  return (
    <div
      className="grid min-w-[40rem] grid-cols-[2.75rem_minmax(12rem,0.9fr)_minmax(20rem,1.6fr)] items-start gap-3 border-b border-base-300 px-3 py-3"
      role="row"
    >
      <div className="flex justify-center pt-1.5" role="cell">
        <input
          aria-label={t('classification_select_row', { name: item.objectName })}
          checked={draft?.selected ?? false}
          className="checkbox checkbox-sm checkbox-primary"
          disabled={busy || !canSelect}
          type="checkbox"
          onChange={(event) =>
            onUpdateDraft(item.objectId, (current) => ({
              ...current,
              selected: event.target.checked,
            }))
          }
        />
      </div>
      <div className="min-w-0 pt-0.5" role="cell" title={formatWindowsPath(item.sourcePath)}>
        <div className="truncate text-sm font-medium text-base-content">{item.objectName}</div>
        {item.currentCategory !== 'Other' && (
          <div className="mt-0.5 text-xs text-base-content/55">
            {categoryLabel(item.currentCategory)}
          </div>
        )}
      </div>
      <div className="min-w-0" role="cell">
        {draft?.mode === 'manual' ? (
          <div className="flex items-start gap-1.5">
            <div className="min-w-0 flex-1">
              <ManualClassificationFields
                busy={busy}
                categoryLabel={categoryLabel}
                draft={draft}
                schema={schema}
                onUseCatalog={() =>
                  onUpdateDraft(item.objectId, (current) => ({
                    ...current,
                    mode: 'canonical',
                  }))
                }
                onChange={(updater) => onUpdateDraft(item.objectId, updater)}
              />
            </div>
            {canIgnore && (
              <button
                type="button"
                className="btn btn-ghost btn-square btn-sm shrink-0 text-base-content/45 hover:text-base-content"
                disabled={busy}
                onClick={() => onIgnore(item.objectId)}
                aria-label={t('classification_ignore_suggestion')}
                title={t('classification_ignore_suggestion')}
              >
                <X size={14} aria-hidden="true" />
              </button>
            )}
          </div>
        ) : (
          <div className="space-y-1.5">
            <div className="flex items-center gap-1.5">
              <div className="min-w-0 flex-1">
                <CanonicalObjectCombobox
                  ariaLabel={t('classification_catalog_search_label')}
                  categoryLabel={categoryLabel}
                  disabled={busy}
                  emptyLabel={t('classification_no_catalog_match')}
                  entries={catalog}
                  entriesByKey={catalogByKey}
                  manualOptionHint={t('classification_catalog_manual_hint')}
                  manualOptionLabel={t('classification_manual')}
                  onSelectManual={() =>
                    onUpdateDraft(item.objectId, (current) => ({
                      ...current,
                      mode: 'manual',
                      selected: false,
                    }))
                  }
                  searchPlaceholder={t('classification_catalog_search_placeholder')}
                  selectedEntryKey={draft?.canonicalEntryKey ?? null}
                  suggestions={item.canonicalSuggestions}
                  onSelect={(entryKey) =>
                    onUpdateDraft(item.objectId, (current) => ({
                      ...current,
                      mode: 'canonical',
                      canonicalEntryKey: entryKey,
                      selected: true,
                    }))
                  }
                />
              </div>
              <button
                type="button"
                className="btn btn-ghost btn-sm shrink-0 text-xs text-base-content/70"
                disabled={busy}
                onClick={() =>
                  onUpdateDraft(item.objectId, (current) => ({
                    ...current,
                    mode: 'manual',
                    selected: false,
                  }))
                }
              >
                {t('classification_manual')}
              </button>
              {canIgnore && (
                <button
                  type="button"
                  className="btn btn-ghost btn-square btn-sm shrink-0 text-base-content/45 hover:text-base-content"
                  disabled={busy}
                  onClick={() => onIgnore(item.objectId)}
                  aria-label={t('classification_ignore_suggestion')}
                  title={t('classification_ignore_suggestion')}
                >
                  <X size={14} aria-hidden="true" />
                </button>
              )}
            </div>
            {(selectedSuggestion || chipSummary) && (
              <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[11px] leading-4">
                {selectedSuggestion && (
                  <span className="inline-flex items-center gap-1.5">
                    <span
                      className={`h-2 w-2 shrink-0 rounded-full ${confidenceDotClass(selectedSuggestion.confidenceTier)}`}
                      aria-hidden="true"
                    />
                    <span
                      className={`font-medium ${confidenceTextClass(selectedSuggestion.confidenceTier)}`}
                    >
                      {t('classification_confidence_tier', {
                        score: selectedSuggestion.confidencePercentage,
                        tier: t(`confidence.${selectedSuggestion.confidenceTier}`),
                      })}
                    </span>
                  </span>
                )}
                {chipSummary && (
                  <span className="truncate text-base-content/50">{chipSummary}</span>
                )}
                {hasEvidence && (
                  <button
                    type="button"
                    className="font-medium text-base-content/60 hover:text-primary hover:underline"
                    onClick={() => setShowEvidence((current) => !current)}
                  >
                    {t('classification_why_suggested')}
                  </button>
                )}
              </div>
            )}
            {showEvidence && selectedSuggestion && hasEvidence && (
              <ul className="space-y-0.5 border-l border-base-300 pl-2.5 text-[11px] text-base-content/65">
                {selectedSuggestion.evidence.map((evidence) => (
                  <li key={`${evidence.source}-${evidence.value}`}>{evidence.value}</li>
                ))}
              </ul>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
