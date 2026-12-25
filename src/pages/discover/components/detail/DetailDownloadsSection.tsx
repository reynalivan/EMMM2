import { useState } from 'react';
import { AlertCircle, ChevronDown, ExternalLink, Globe, Loader2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { ObjectSummary } from '@/entities/game-object';
import type {
  BrowserDownloadDto,
  DiscoverFileEntryDto,
  DiscoverModDetailDto,
  DiscoverModSummaryDto,
} from '@/shared/api/tauri/bindings';
import { isSafeExternalHttpUrl, openSafeExternalUrl } from '@/shared/lib/externalUrl';
import type {
  DiscoverInstallAction,
  TrackedDiscoverInstall,
} from '../../model/useDiscoverInstallStore';
import { formatDiscoverError } from '../../utils/formatDiscoverError';
import type { TargetRecommendation } from '../../utils/recommendTargetObject';
import { selectMatchingDownload } from '../../utils/selectMatchingDownload';
import { DetailFileRow } from './DetailFileRow';
import { DetailTargetObjectSelect } from './DetailTargetObjectSelect';

interface DetailDownloadsSectionProps {
  activeData: DiscoverModDetailDto | DiscoverModSummaryDto | undefined;
  detail: DiscoverModDetailDto | undefined;
  objects: ObjectSummary[];
  selectedObjectId: string;
  recommendation: TargetRecommendation | null;
  effectiveBlockedError: string | null;
  isLoading: boolean;
  error: unknown;
  downloads: BrowserDownloadDto[];
  trackedInstalls: Record<string, TrackedDiscoverInstall>;
  installingFileId: number | null;
  highlightFileId: number | null;
  pausePending: boolean;
  resumePending: boolean;
  cancelPending: boolean;
  onSelectObject: (value: string) => void;
  onOpenInWebBrowser: () => void;
  onInstall: (file: DiscoverFileEntryDto, action: DiscoverInstallAction) => void;
  onPause: (id: string) => void;
  onResume: (id: string) => void;
  onCancel: (id: string) => void;
  onOpenModInbox: () => void;
}

export function DetailDownloadsSection({
  activeData,
  detail,
  objects,
  selectedObjectId,
  recommendation,
  effectiveBlockedError,
  isLoading,
  error,
  downloads,
  trackedInstalls,
  installingFileId,
  highlightFileId,
  pausePending,
  resumePending,
  cancelPending,
  onSelectObject,
  onOpenInWebBrowser,
  onInstall,
  onPause,
  onResume,
  onCancel,
  onOpenModInbox,
}: DetailDownloadsSectionProps) {
  const { t } = useTranslation('discover');
  const [targetPickerOpen, setTargetPickerOpen] = useState(false);

  const selectedObject = objects.find((obj) => obj.id === selectedObjectId) ?? null;
  const targetSummary = selectedObject
    ? selectedObject.name
    : recommendation?.kind === 'catalog' && recommendation.catalogEntry
      ? recommendation.catalogEntry.name
      : t('detail.auto_detect');

  return (
    <section className="space-y-3 rounded-xl border border-base-content/10 bg-base-200 p-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-2">
          <h3 className="text-sm font-semibold text-base-content">
            {t('detail.download_section_title')}
          </h3>
          {activeData?.mapped_category && (
            <span className="badge badge-sm badge-ghost border border-base-content/10 text-[11px] text-base-content/70">
              {activeData.mapped_category}
            </span>
          )}
        </div>

        <button
          type="button"
          aria-expanded={targetPickerOpen}
          onClick={() => setTargetPickerOpen((v) => !v)}
          className="btn btn-ghost btn-xs gap-1 border border-base-content/15 text-xs font-normal text-base-content/85 hover:text-base-content"
        >
          <span className="text-base-content/65">{t('detail.target_object')}:</span>
          <span className="max-w-36 truncate font-medium text-base-content">{targetSummary}</span>
          <ChevronDown
            className={`h-3 w-3 shrink-0 transition-transform duration-150 ${
              targetPickerOpen ? 'rotate-180' : ''
            }`}
            aria-hidden="true"
          />
        </button>
      </div>

      {targetPickerOpen && (
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-base-content/10 bg-base-100/70 px-3 py-2">
          <span className="text-[11px] text-base-content/70">
            {activeData?.mapped_category
              ? `${t('detail.auto_category')}: ${activeData.category_name} (${activeData.mapped_category})`
              : t('detail.download_section_desc')}
          </span>
          <DetailTargetObjectSelect
            objects={objects}
            selectedObjectId={selectedObjectId}
            recommendation={recommendation}
            preferredCategory={activeData?.mapped_category}
            onChange={(value) => {
              onSelectObject(value);
              setTargetPickerOpen(false);
            }}
          />
        </div>
      )}

      {effectiveBlockedError && (
        <div className="alert alert-warning text-xs">
          <AlertCircle className="h-4 w-4 shrink-0" />
          <div className="flex-1">
            <div className="font-semibold">{t('detail.blocked_title')}</div>
            <div className="opacity-80">{t('detail.blocked_desc')}</div>
          </div>
          <button
            type="button"
            onClick={onOpenInWebBrowser}
            className="btn btn-xs btn-primary gap-1"
          >
            <Globe className="h-3 w-3" />
            <span>{t('detail.open_web_browser')}</span>
          </button>
        </div>
      )}

      {isLoading ? (
        <div className="flex items-center justify-center gap-2.5 py-6 text-xs text-base-content/70">
          <Loader2 className="h-4 w-4 animate-spin text-primary" />
          <span>{t('detail.loading_files')}</span>
        </div>
      ) : error ? (
        <div className="alert alert-error text-xs">
          <AlertCircle className="h-4 w-4 shrink-0" />
          <span>{formatDiscoverError(error, t)}</span>
        </div>
      ) : detail?.files && detail.files.length > 0 ? (
        <div className="space-y-2">
          {detail.files.map((file) => {
            const matchingDownload = selectMatchingDownload(downloads, file);
            return (
              <DetailFileRow
                key={file.id}
                file={file}
                matchingDownload={matchingDownload}
                trackedInstall={matchingDownload ? trackedInstalls[matchingDownload.id] : undefined}
                installingFileId={installingFileId}
                highlighted={highlightFileId != null && highlightFileId === file.id}
                pausePending={pausePending}
                resumePending={resumePending}
                cancelPending={cancelPending}
                onInstall={onInstall}
                onPause={onPause}
                onResume={onResume}
                onCancel={onCancel}
                onOpenModInbox={onOpenModInbox}
              />
            );
          })}
        </div>
      ) : (
        <div className="py-4 text-center text-xs text-base-content/70">{t('detail.no_files')}</div>
      )}

      {detail?.alternate_sources && detail.alternate_sources.length > 0 && (
        <div className="space-y-1.5 border-t border-base-content/10 pt-3">
          <div className="text-xs font-semibold text-base-content/75">
            {t('detail.alternate_sources')}
          </div>
          <div className="space-y-1.5">
            {detail.alternate_sources.map((src, idx) => (
              <div
                key={`${src.url}-${idx}`}
                className="flex items-center justify-between gap-3 rounded-lg border border-base-content/10 bg-base-100 px-3 py-2 text-xs"
              >
                <span className="min-w-0 truncate text-base-content/80">
                  {src.description || src.url}
                </span>
                {isSafeExternalHttpUrl(src.url) && (
                  <button
                    type="button"
                    onClick={() => void openSafeExternalUrl(src.url)}
                    className="btn btn-xs btn-ghost shrink-0 gap-1 text-primary"
                  >
                    <span>{t('detail.open_mirror')}</span>
                    <ExternalLink className="h-3 w-3" />
                  </button>
                )}
              </div>
            ))}
          </div>
        </div>
      )}
    </section>
  );
}
