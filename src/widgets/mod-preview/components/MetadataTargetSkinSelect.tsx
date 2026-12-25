import { useTranslation } from 'react-i18next';
import type { TargetSkinState } from '../hooks/useTargetSkinState';

interface MetadataTargetSkinSelectProps {
  inputId: string;
  gameId: string | null;
  modId: string | null;
  targetSkinSource: string | null;
  canEdit: boolean;
  state: TargetSkinState;
}

export function MetadataTargetSkinSelect({
  inputId,
  gameId,
  modId,
  targetSkinSource,
  canEdit,
  state,
}: MetadataTargetSkinSelectProps) {
  const { t } = useTranslation(['preview']);
  if (!gameId || !modId || (state.skinOptions.length === 0 && !state.selectedSkin)) {
    return null;
  }

  return (
    <div className="mt-2.5 flex items-center justify-between gap-2 border-t border-base-content/8 pt-2.5 text-xs">
      <label htmlFor={inputId} className="flex items-center gap-1.5 text-base-content/65 shrink-0">
        <span>{t('preview:metadata.target_skin', 'Target skin')}</span>
        {targetSkinSource === 'auto' && state.selectedSkin && (
          <span className="badge badge-xs badge-ghost">
            {t('preview:metadata.target_skin_auto_label', 'Auto')}
          </span>
        )}
      </label>
      <select
        id={inputId}
        className="select select-bordered select-xs max-w-44"
        value={state.selectedSkin}
        disabled={!canEdit || state.isUpdatingSkin}
        onChange={(event) => state.onChange(event.target.value)}
      >
        <option value="">{t('preview:metadata.target_skin_auto', 'Auto (infer from INI)')}</option>
        {state.skinOptions.map((skinName) => (
          <option key={skinName} value={skinName}>
            {skinName}
          </option>
        ))}
      </select>
    </div>
  );
}
