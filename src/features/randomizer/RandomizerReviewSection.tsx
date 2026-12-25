import { useTranslation } from 'react-i18next';
import type { RandomizedLoadoutPreview } from '../../shared/api/tauri/bindings';
import { proposalSlotKey } from './randomizerHelpers';

interface RandomizerReviewSectionProps {
  preview: RandomizedLoadoutPreview;
  lockedCount: number;
  hasWarnings: boolean;
  warningsAcknowledged: boolean;
  applying: boolean;
  onToggleAcknowledge: (checked: boolean) => void;
}

export function RandomizerReviewSection({
  preview,
  lockedCount,
  hasWarnings,
  warningsAcknowledged,
  applying,
  onToggleAcknowledge,
}: RandomizerReviewSectionProps) {
  const { t } = useTranslation('collections');

  return (
    <section className="mt-4 space-y-2 rounded-lg border border-primary/30 bg-primary/5 p-3">
      <h4 className="font-semibold text-sm">{t('randomizer.review_title')}</h4>
      <p className="text-xs opacity-70">
        {t('randomizer.review_totals', {
          enable: preview.enable_count,
          disable: preview.disable_count,
          keep: lockedCount,
        })}
      </p>
      <ul className="space-y-1 text-xs">
        {preview.items.map((item) => (
          <li key={`${proposalSlotKey(item)}::${item.selected_mod_id}`}>
            <span className="font-medium">{item.object_name}</span>
            {item.target_skin && (
              <span className="ml-1 badge badge-xs badge-ghost">{item.target_skin}</span>
            )}{' '}
            {item.is_vanilla
              ? t('randomizer.review_vanilla', { count: item.disable_count })
              : item.mode === 'exclusive'
                ? t('randomizer.review_replace', {
                    name: item.selected_mod_name,
                    count: item.disable_count,
                  })
                : t('randomizer.review_add', { name: item.selected_mod_name })}
          </li>
        ))}
      </ul>
      {hasWarnings && (
        <div className="alert alert-warning text-xs py-2">
          <div>
            {preview.unsafe_mod_names.length > 0 && (
              <p>
                {t('randomizer.warning_unsafe', {
                  names: preview.unsafe_mod_names.join(', '),
                })}
              </p>
            )}
            {preview.runtime_conflicts.length > 0 && (
              <p>
                {t('randomizer.warning_conflicts', {
                  count: preview.runtime_conflicts.length,
                })}
              </p>
            )}
            <label className="label cursor-pointer justify-start gap-2 p-0 mt-2">
              <input
                type="checkbox"
                className="checkbox checkbox-xs"
                checked={warningsAcknowledged}
                onChange={(event) => onToggleAcknowledge(event.target.checked)}
                disabled={applying}
              />
              <span className="label-text text-xs">{t('randomizer.warning_acknowledge')}</span>
            </label>
          </div>
        </div>
      )}
    </section>
  );
}
