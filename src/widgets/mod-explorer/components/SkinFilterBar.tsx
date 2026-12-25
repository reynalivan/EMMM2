import { useTranslation } from 'react-i18next';

interface SkinFilterBarProps {
  availableSkins: string[];
  activeSkinFilter: string;
  onSelectSkin: (skin: string) => void;
}

export function SkinFilterBar({
  availableSkins,
  activeSkinFilter,
  onSelectSkin,
}: SkinFilterBarProps) {
  const { t } = useTranslation(['grid']);
  if (availableSkins.length === 0) return null;

  return (
    <div
      className="flex items-center gap-1.5 overflow-x-auto border-b border-base-content/5 px-3 py-1.5"
      role="group"
      aria-label={t('grid:toolbar.skin_filter_label', 'Filter by sub-skin')}
    >
      <button
        type="button"
        className={`btn btn-xs h-6 min-h-6 rounded-full px-2.5 ${
          activeSkinFilter === '__all__' ? 'btn-primary' : 'btn-ghost'
        }`}
        onClick={() => onSelectSkin('__all__')}
      >
        {t('grid:toolbar.skin_all', 'All skins')}
      </button>
      {availableSkins.map((skinName) => (
        <button
          key={skinName}
          type="button"
          className={`btn btn-xs h-6 min-h-6 rounded-full px-2.5 whitespace-nowrap ${
            activeSkinFilter.toLowerCase() === skinName.toLowerCase() ? 'btn-primary' : 'btn-ghost'
          }`}
          onClick={() => onSelectSkin(skinName)}
        >
          {skinName}
        </button>
      ))}
      <button
        type="button"
        className={`btn btn-xs h-6 min-h-6 rounded-full px-2.5 whitespace-nowrap ${
          activeSkinFilter === '__shared__' ? 'btn-primary' : 'btn-ghost'
        }`}
        onClick={() => onSelectSkin('__shared__')}
      >
        {t('grid:toolbar.skin_shared', 'Shared / Unassigned')}
      </button>
    </div>
  );
}
