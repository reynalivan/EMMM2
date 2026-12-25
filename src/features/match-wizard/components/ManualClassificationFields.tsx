import { useTranslation } from 'react-i18next';
import type { GameSchema, JsonValue, StableCategory } from '../../../shared/api/tauri/bindings.gen';
import { CATEGORIES, isJsonObject, type Draft } from './objectClassificationModel';

type ManualClassificationFieldsProps = {
  busy: boolean;
  categoryLabel: (category: string) => string;
  draft: Draft;
  schema: GameSchema | null;
  onUseCatalog: () => void;
  onChange: (updater: (current: Draft) => Draft) => void;
};

export function ManualClassificationFields({
  busy,
  categoryLabel,
  draft,
  schema,
  onUseCatalog,
  onChange,
}: ManualClassificationFieldsProps) {
  const { t } = useTranslation(['match_wizard']);
  const categoryDef = schema?.categories.find((category) => category.name === draft.category);
  const metadata = isJsonObject(draft.metadata) ? draft.metadata : {};

  return (
    <div className="space-y-2">
      <div className="flex items-center justify-between gap-2">
        <span className="text-xs font-semibold uppercase tracking-wide text-primary">
          {t('classification_manual')}
        </span>
        <button
          className="btn btn-ghost btn-xs"
          disabled={busy}
          type="button"
          onClick={onUseCatalog}
        >
          {t('classification_use_catalog')}
        </button>
      </div>
      <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
        <label className="block">
          <span className="text-xs text-base-content/60">{t('classification_object_type')}</span>
          <select
            aria-label={t('classification_object_type')}
            className="select select-bordered select-sm w-full"
            disabled={busy}
            value={draft.category}
            onChange={(event) => {
              const category = event.target.value as StableCategory;
              onChange((current) => ({
                ...current,
                category,
                subCategory: null,
                metadata: {} as Record<string, JsonValue>,
                selected: true,
              }));
            }}
          >
            {CATEGORIES.map((category) => (
              <option key={category} value={category}>
                {categoryLabel(category)}
              </option>
            ))}
          </select>
        </label>
        {categoryDef?.subcategories && categoryDef.subcategories.length > 0 && (
          <label className="block">
            <span className="text-xs text-base-content/60">{t('classification_subcategory')}</span>
            <select
              aria-label={t('classification_subcategory')}
              className="select select-bordered select-xs w-full"
              disabled={busy}
              value={draft.subCategory ?? ''}
              onChange={(event) =>
                onChange((current) => ({
                  ...current,
                  subCategory: event.target.value || null,
                }))
              }
            >
              <option value="" />
              {categoryDef.subcategories.map((subcategory) => (
                <option key={subcategory}>{subcategory}</option>
              ))}
            </select>
          </label>
        )}
        {categoryDef?.filters?.map((filter) => (
          <label className="block" key={filter.key}>
            <span className="text-xs opacity-60">{filter.label}</span>
            <select
              className="select select-bordered select-xs w-full"
              disabled={busy}
              value={String(metadata[filter.key] ?? '')}
              onChange={(event) =>
                onChange((current) => ({
                  ...current,
                  metadata: {
                    ...metadata,
                    [filter.key]: event.target.value,
                  },
                }))
              }
            >
              <option value="" />
              {filter.options.map((option) => (
                <option key={option}>{option}</option>
              ))}
            </select>
          </label>
        ))}
      </div>
    </div>
  );
}
