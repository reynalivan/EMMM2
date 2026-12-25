import { useTranslation } from 'react-i18next';

interface ImportBatchWizardFooterProps {
  terminal: boolean;
  processing: boolean;
  unresolvedCount: number;
  actionableCount: number;
  recoveryCount: number;
  hasReplacementItems: boolean;
  relinkCollections: boolean;
  onRelinkChange: (next: boolean) => void;
  onCancel: () => void;
  onClose: () => void;
  onCommit: () => void;
}

export function ImportBatchWizardFooter({
  terminal,
  processing,
  unresolvedCount,
  actionableCount,
  recoveryCount,
  hasReplacementItems,
  relinkCollections,
  onRelinkChange,
  onCancel,
  onClose,
  onCommit,
}: ImportBatchWizardFooterProps) {
  const { t } = useTranslation(['match_wizard', 'common']);
  const statusText = terminal
    ? t('footer.finished')
    : unresolvedCount > 0
      ? t('footer.resolve_first', { count: unresolvedCount })
      : actionableCount > 0
        ? recoveryCount > 0
          ? t('footer.recovery', { count: recoveryCount })
          : t('footer.ready', { count: actionableCount })
        : t('footer.no_items');
  const commitLabel =
    recoveryCount > 0
      ? t('actions.resume')
      : actionableCount === 0
        ? t('actions.import_none')
        : t('actions.import', { count: actionableCount });

  return (
    <footer className="flex flex-wrap items-center justify-between gap-3 border-t border-base-300 px-5 py-3">
      <div className="flex flex-wrap items-center gap-3">
        <p className="text-xs text-base-content/60">{statusText}</p>
        {!terminal && hasReplacementItems && (
          <label
            className="flex cursor-pointer items-center gap-1.5 text-xs text-base-content/80"
            title={t('footer.relink_collections_hint')}
          >
            <input
              type="checkbox"
              className="checkbox checkbox-primary checkbox-xs"
              checked={relinkCollections}
              disabled={processing}
              onChange={(event) => onRelinkChange(event.target.checked)}
            />
            <span>{t('footer.relink_collections')}</span>
          </label>
        )}
      </div>
      <div className="flex gap-2">
        {!terminal && (
          <button type="button" className="btn btn-ghost" disabled={processing} onClick={onCancel}>
            {t('common:actions.cancel')}
          </button>
        )}
        {terminal ? (
          <button type="button" className="btn btn-primary" onClick={onClose}>
            {t('common:actions.close')}
          </button>
        ) : (
          <button
            type="button"
            className="btn btn-primary"
            disabled={processing || actionableCount === 0 || unresolvedCount > 0}
            onClick={onCommit}
          >
            {commitLabel}
          </button>
        )}
      </div>
    </footer>
  );
}
