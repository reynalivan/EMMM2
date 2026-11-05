import { MousePointerClick } from 'lucide-react';
import { useTranslation } from 'react-i18next';

export default function ExplorerEmptyState() {
  const { t } = useTranslation('layout');

  return (
    <div className="flex h-full flex-col items-center justify-center bg-base-100 p-6 pt-[var(--workspace-panel-content-inset)] text-center text-base-content/65 select-none">
      <MousePointerClick size={24} className="mb-3 text-base-content/50" strokeWidth={1.5} />
      <h3 className="mb-1 text-base font-medium text-base-content">{t('empty.no_selection')}</h3>
      <p className="max-w-xs text-sm leading-relaxed text-base-content/70">
        {t('empty.select_category')}
      </p>
    </div>
  );
}
