import { useEffect, useMemo, useState } from 'react';
import { ExternalLink, History, MessageSquare, Scale, Users, Video } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { DiscoverModDetailDto } from '@/shared/api/tauri/bindings';
import { isSafeExternalHttpUrl, openSafeExternalUrl } from '@/shared/lib/externalUrl';
import { DiscoverRichText } from '../DiscoverRichText';
import { filterVisibleComments } from '../../utils/filterVisibleComments';
import { CommunityPostsSection } from './CommunityPostsSection';

interface DetailMetadataAccordionsProps {
  detail?: DiscoverModDetailDto;
  isLoading: boolean;
  onFilterByTag?: (tag: string) => void;
  onClose: () => void;
}

export function DetailMetadataAccordions({
  detail,
  isLoading,
  onFilterByTag,
  onClose,
}: DetailMetadataAccordionsProps) {
  const { t } = useTranslation('discover');
  const visibleComments = useMemo(
    () => filterVisibleComments(detail?.comments ?? []),
    [detail?.comments],
  );
  const updates = useMemo(() => detail?.updates ?? [], [detail?.updates]);
  const hasComments = visibleComments.length > 0;
  const hasUpdates = updates.length > 0;
  const hasCredits = Boolean(detail?.credits && detail.credits.length > 0);
  const hasLicense = Boolean(detail?.license_checklist);
  const [activeTab, setActiveTab] = useState<'comments' | 'updates'>(() =>
    hasComments ? 'comments' : 'updates',
  );

  useEffect(() => {
    setActiveTab(hasComments ? 'comments' : 'updates');
  }, [detail?.id, hasComments, hasUpdates]);

  const effectiveTab: 'comments' | 'updates' =
    activeTab === 'comments' && hasComments
      ? 'comments'
      : activeTab === 'updates' && hasUpdates
        ? 'updates'
        : hasComments
          ? 'comments'
          : 'updates';

  return (
    <>
      {detail?.embed_urls && detail.embed_urls.length > 0 && (
        <section className="space-y-2 rounded-xl border border-base-content/10 bg-base-200 px-4 py-3">
          <div className="flex items-center gap-2 text-xs font-semibold text-base-content/75">
            <Video className="h-3.5 w-3.5 text-primary" aria-hidden="true" />
            <span>{t('detail.videos_title')}</span>
          </div>
          <div className="flex flex-wrap gap-2">
            {detail.embed_urls.filter(isSafeExternalHttpUrl).map((embedUrl, idx) => (
              <button
                key={`${embedUrl}-${idx}`}
                type="button"
                onClick={() => void openSafeExternalUrl(embedUrl)}
                className="btn btn-xs btn-ghost gap-1.5 border border-base-content/10 bg-base-100"
              >
                <ExternalLink className="h-3 w-3 text-primary" aria-hidden="true" />
                <span className="max-w-56 truncate">
                  {t('detail.open_video')} ({idx + 1})
                </span>
              </button>
            ))}
          </div>
        </section>
      )}

      {detail?.tags && detail.tags.length > 0 && (
        <div className="flex flex-wrap gap-1.5">
          {detail.tags.map((tag) =>
            onFilterByTag ? (
              <button
                key={tag}
                type="button"
                title={t('detail.filter_by_tag', { tag })}
                onClick={() => {
                  onFilterByTag(tag);
                  onClose();
                }}
                className="badge badge-sm badge-ghost cursor-pointer border border-base-content/10 text-base-content/75 transition-colors hover:border-primary/40 hover:text-primary"
              >
                {tag}
              </button>
            ) : (
              <span
                key={tag}
                className="badge badge-sm badge-ghost border border-base-content/10 text-base-content/75"
              >
                {tag}
              </span>
            ),
          )}
        </div>
      )}

      <section className="space-y-2">
        <h3 className="text-xs font-semibold text-base-content/75">{t('detail.author_notes')}</h3>
        <div className="space-y-3 rounded-xl border border-base-content/10 bg-base-200 p-4">
          {isLoading && !detail ? (
            <div className="h-14 animate-pulse rounded bg-base-300" />
          ) : (
            <DiscoverRichText
              html={detail?.description_html}
              fallbackLines={detail?.description_lines ?? []}
              emptyText={t('detail.no_description')}
            />
          )}

          {(hasCredits || hasLicense) && (
            <div className="space-y-2 border-t border-base-content/10 pt-2.5">
              {hasCredits && detail?.credits && (
                <details className="text-xs">
                  <summary className="flex cursor-pointer items-center gap-1.5 text-[11px] font-medium text-base-content/70 hover:text-base-content">
                    <Users className="h-3 w-3 text-primary" aria-hidden="true" />
                    <span>{t('detail.credits')}</span>
                  </summary>
                  <div className="mt-2 grid grid-cols-1 gap-x-4 gap-y-1.5 rounded-lg bg-base-100/70 px-3 py-2 text-[11px] sm:grid-cols-2">
                    {detail.credits.map((group, idx) => (
                      <div key={`${group.group_name}-${idx}`} className="truncate">
                        <span className="font-medium text-base-content/65">
                          {group.group_name}:{' '}
                        </span>
                        <span className="text-base-content/85">{group.authors.join(', ')}</span>
                      </div>
                    ))}
                  </div>
                </details>
              )}

              {hasLicense && detail?.license_checklist && (
                <details className="text-xs">
                  <summary className="flex cursor-pointer items-center gap-1.5 text-[11px] font-medium text-base-content/70 hover:text-base-content">
                    <Scale className="h-3 w-3 text-primary" aria-hidden="true" />
                    <span>{t('detail.license_title')}</span>
                  </summary>
                  <div className="mt-2 grid grid-cols-1 gap-2 rounded-lg bg-base-100/70 px-3 py-2 text-[11px] sm:grid-cols-3">
                    {(detail.license_checklist.yes?.length ?? 0) > 0 && (
                      <div className="space-y-0.5">
                        <div className="font-semibold text-success">{t('detail.license_yes')}</div>
                        <ul className="space-y-0.5 text-base-content/75">
                          {(detail.license_checklist.yes ?? []).map((item) => (
                            <li key={item}>{item}</li>
                          ))}
                        </ul>
                      </div>
                    )}
                    {(detail.license_checklist.ask?.length ?? 0) > 0 && (
                      <div className="space-y-0.5">
                        <div className="font-semibold text-warning">{t('detail.license_ask')}</div>
                        <ul className="space-y-0.5 text-base-content/75">
                          {(detail.license_checklist.ask ?? []).map((item) => (
                            <li key={item}>{item}</li>
                          ))}
                        </ul>
                      </div>
                    )}
                    {(detail.license_checklist.no?.length ?? 0) > 0 && (
                      <div className="space-y-0.5">
                        <div className="font-semibold text-error">{t('detail.license_no')}</div>
                        <ul className="space-y-0.5 text-base-content/75">
                          {(detail.license_checklist.no ?? []).map((item) => (
                            <li key={item}>{item}</li>
                          ))}
                        </ul>
                      </div>
                    )}
                  </div>
                </details>
              )}
            </div>
          )}
        </div>
      </section>

      {(hasComments || hasUpdates) && (
        <section className="overflow-hidden rounded-xl border border-base-content/10 bg-base-200">
          <div
            role="tablist"
            className="flex items-center gap-1 border-b border-base-content/10 px-3 pt-1"
          >
            {hasComments && (
              <button
                type="button"
                role="tab"
                aria-selected={effectiveTab === 'comments'}
                onClick={() => setActiveTab('comments')}
                className={`inline-flex items-center gap-1.5 border-b-2 px-2.5 py-2 text-xs font-semibold transition-colors ${
                  effectiveTab === 'comments'
                    ? 'border-primary text-base-content'
                    : 'border-transparent text-base-content/65 hover:text-base-content'
                }`}
              >
                <MessageSquare className="h-3.5 w-3.5 text-primary" aria-hidden="true" />
                <span>{t('detail.community_posts', { count: visibleComments.length })}</span>
              </button>
            )}
            {hasUpdates && (
              <button
                type="button"
                role="tab"
                aria-selected={effectiveTab === 'updates'}
                onClick={() => setActiveTab('updates')}
                className={`inline-flex items-center gap-1.5 border-b-2 px-2.5 py-2 text-xs font-semibold transition-colors ${
                  effectiveTab === 'updates'
                    ? 'border-primary text-base-content'
                    : 'border-transparent text-base-content/65 hover:text-base-content'
                }`}
              >
                <History className="h-3.5 w-3.5 text-primary" aria-hidden="true" />
                <span>{t('detail.changelog', { count: updates.length })}</span>
              </button>
            )}
          </div>

          <div role="tabpanel" className="p-3">
            {effectiveTab === 'comments' && hasComments ? (
              <CommunityPostsSection comments={visibleComments} embedded />
            ) : (
              <div className="space-y-3">
                {updates.map((upd, idx) => (
                  <div
                    key={`${upd.title}-${idx}`}
                    className="space-y-1 rounded-lg border border-base-content/10 bg-base-100 p-3 text-xs"
                  >
                    <div className="flex items-center justify-between gap-2 font-medium text-base-content">
                      <span>{upd.title}</span>
                      {upd.version && (
                        <span className="badge badge-xs badge-ghost font-mono">
                          v{upd.version.replace(/^v/i, '')}
                        </span>
                      )}
                    </div>
                    {upd.changes.map((line, i) => (
                      <p key={i} className="text-[11px] leading-relaxed text-base-content/75">
                        {line}
                      </p>
                    ))}
                  </div>
                ))}
              </div>
            )}
          </div>
        </section>
      )}
    </>
  );
}
