import { ExternalLink, Link2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { DiscoverModDetailDto } from '@/shared/api/tauri/bindings';
import { isSafeExternalHttpUrl, openSafeExternalUrl } from '@/shared/lib/externalUrl';

type DiscoverRequirementItem = NonNullable<DiscoverModDetailDto['requirements']>[number];

interface DetailRequirementsSectionProps {
  requirements: DiscoverRequirementItem[];
  knownGbIds?: ReadonlySet<number>;
}

export function DetailRequirementsSection({
  requirements,
  knownGbIds,
}: DetailRequirementsSectionProps) {
  const { t } = useTranslation('discover');
  if (requirements.length === 0) return null;

  return (
    <section className="space-y-2 rounded-xl border border-warning/30 bg-warning/10 px-4 py-3">
      <div className="flex items-center gap-2 text-xs font-semibold text-base-content">
        <Link2 className="h-3.5 w-3.5 text-warning" aria-hidden="true" />
        <span>{t('detail.requirements_title')}</span>
      </div>
      <div className="flex flex-wrap gap-2">
        {requirements.map((req, idx) => {
          const reqGbId = req.gb_item_id ?? null;
          const isReqInstalled = reqGbId !== null && knownGbIds ? knownGbIds.has(reqGbId) : null;
          const statusChip =
            isReqInstalled === true ? (
              <span className="badge badge-xs badge-success">{t('detail.req_installed')}</span>
            ) : isReqInstalled === false ? (
              <span className="badge badge-xs badge-warning">{t('detail.req_missing')}</span>
            ) : null;
          return req.url && isSafeExternalHttpUrl(req.url) ? (
            <button
              key={`${req.name}-${idx}`}
              type="button"
              onClick={() => req.url && void openSafeExternalUrl(req.url)}
              className="btn btn-xs gap-1.5 border border-base-content/15 bg-base-100 text-base-content hover:border-primary/50"
            >
              <span>{req.name}</span>
              {statusChip}
              <ExternalLink className="h-3 w-3 text-primary" aria-hidden="true" />
            </button>
          ) : (
            <span
              key={`${req.name}-${idx}`}
              className="badge badge-sm gap-1.5 border border-base-content/15 bg-base-100 text-base-content"
            >
              <span>{req.name}</span>
              {statusChip}
            </span>
          );
        })}
      </div>
    </section>
  );
}
