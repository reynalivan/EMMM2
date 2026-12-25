import { useTranslation } from 'react-i18next';
import type { ObjectSummary } from '@/entities/game-object';
import type { TargetRecommendation } from '../../utils/recommendTargetObject';

interface DetailTargetObjectSelectProps {
  objects: ObjectSummary[];
  selectedObjectId: string;
  recommendation: TargetRecommendation | null;
  preferredCategory?: string | null;
  onChange: (value: string) => void;
}

export function DetailTargetObjectSelect({
  objects,
  selectedObjectId,
  recommendation,
  preferredCategory,
  onChange,
}: DetailTargetObjectSelectProps) {
  const { t } = useTranslation('discover');
  const recommendedObjectId =
    recommendation?.kind === 'object' ? (recommendation.object?.id ?? null) : null;
  const catalogSuggestion =
    recommendation?.kind === 'catalog' ? (recommendation.catalogEntry ?? null) : null;

  const canonicalOrder = ['Character', 'Weapon', 'UI', 'Other'];
  const orderedCats = [
    ...(preferredCategory ? [preferredCategory] : []),
    ...canonicalOrder.filter((category) => category !== preferredCategory),
  ];
  const grouped = new Map<string, ObjectSummary[]>();
  for (const obj of objects) {
    const category = obj.object_type || 'Other';
    const list = grouped.get(category) ?? [];
    list.push(obj);
    grouped.set(category, list);
  }
  const extraCats = Array.from(grouped.keys()).filter(
    (category) => !orderedCats.includes(category),
  );
  const formatOptionLabel = (obj: ObjectSummary) =>
    recommendedObjectId === obj.id
      ? `${obj.name} · ${t('detail.recommended_badge', 'Recommended')}`
      : obj.name;

  const reasonLabel = recommendation
    ? t(`detail.match_source.${recommendation.source}`, {
        defaultValue: recommendation.source,
      })
    : null;

  return (
    <div className="flex flex-wrap items-center gap-2">
      <div className="flex items-center gap-1.5">
        <label
          htmlFor="gb-target-object"
          className="whitespace-nowrap text-xs text-base-content/70"
        >
          {t('detail.target_object')}
        </label>
        {reasonLabel && (
          <span
            data-testid="target-match-reason"
            className="badge badge-xs badge-ghost border border-base-content/10 text-[11px] text-base-content/70"
          >
            {reasonLabel}
          </span>
        )}
      </div>
      <select
        id="gb-target-object"
        value={selectedObjectId}
        onChange={(event) => onChange(event.target.value)}
        className="select select-bordered select-sm text-xs"
      >
        <option value="">
          {catalogSuggestion
            ? `${t('detail.catalog_recommended_prefix', 'New')}: ${catalogSuggestion.name} (${catalogSuggestion.category}) · ${t('detail.recommended_badge', 'Recommended')}`
            : t('detail.auto_detect')}
        </option>
        {[...orderedCats, ...extraCats].map((cat) => {
          const list = grouped.get(cat);
          if (!list || list.length === 0) return null;
          return (
            <optgroup key={cat} label={cat}>
              {list.map((obj) => (
                <option key={obj.id} value={obj.id}>
                  {formatOptionLabel(obj)}
                </option>
              ))}
            </optgroup>
          );
        })}
      </select>
    </div>
  );
}
