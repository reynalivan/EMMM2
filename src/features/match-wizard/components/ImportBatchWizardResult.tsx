import { Check } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { ImportBatch, ImportBatchReport } from '../../../shared/api/tauri/bindings.gen';
import { ImportResultDialog } from '../ImportResultDialog';

interface ImportBatchWizardResultProps {
  batch: ImportBatch;
  report: ImportBatchReport;
  onClose: () => void;
  onReviewRemaining?: () => void;
}

export function ImportBatchWizardResult({
  batch,
  report,
  onClose,
  onReviewRemaining,
}: ImportBatchWizardResultProps) {
  const { t } = useTranslation(['match_wizard', 'common']);
  const incomplete = report.failed > 0 || report.collisions > 0 || report.metadataPending > 0;
  const hasRemaining = batch.items.some(
    (item) => !['done', 'skipped', 'cancelled'].includes(item.status),
  );
  const importedCount = report.moved + report.reallocated + report.createdCanonicalFolders;
  const summaryParts = [
    importedCount > 0 && t('result.imported', { count: importedCount }),
    report.skipped > 0 && t('result.skipped', { count: report.skipped }),
    report.collisions > 0 && t('result.collisions', { count: report.collisions }),
    report.metadataPending > 0 && t('result.pending', { count: report.metadataPending }),
    report.failed > 0 && t('result.failed', { count: report.failed }),
  ].filter((part): part is string => Boolean(part));
  const summaryText =
    summaryParts.length > 0
      ? summaryParts.join(' · ')
      : t('result_summary', {
          moved: report.moved,
          reallocated: report.reallocated,
          created: report.createdCanonicalFolders,
          skipped: report.skipped,
          collisions: report.collisions,
          pending: report.metadataPending,
          failed: report.failed,
        });

  return (
    <ImportResultDialog onClose={onClose}>
      <div className="modal-box max-w-lg bg-base-200">
        <h2 id="import-result-title" className="text-lg font-bold">
          {t(incomplete || hasRemaining ? 'result.partial' : 'result.success')}
        </h2>
        <div
          className={`mt-4 flex items-start gap-3 text-sm ${incomplete ? 'text-warning' : 'text-base-content'}`}
          role="status"
        >
          {!incomplete && <Check size={20} className="shrink-0 text-success" aria-hidden="true" />}
          <p>{summaryText}</p>
        </div>
        <div className="modal-action">
          {hasRemaining && onReviewRemaining && (
            <button type="button" className="btn btn-ghost" onClick={onReviewRemaining}>
              {t('result.review_remaining')}
            </button>
          )}
          <button type="button" className="btn btn-primary" onClick={onClose} autoFocus>
            {t('common:actions.close')}
          </button>
        </div>
      </div>
    </ImportResultDialog>
  );
}
