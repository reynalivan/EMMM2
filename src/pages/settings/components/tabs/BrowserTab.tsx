import { formatAppError } from '../../../../shared/lib/appError';
import { Trash2 } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query';
import { commands } from '../../../../shared/api/tauri/bindings';
import { useToastStore } from '@/shared/ui/toast';
import { useAppStore } from '@/app/store';
import { publishQueryScopes } from '@/shared/lib/queryRefresh';
import { SettingsRow, SettingsSection } from '../SettingsLayout';

const LEGACY_BROWSER_STORE_KEY = 'emmm-browser-store';
const DEFAULT_HOMEPAGE = 'https://www.google.com';

type HomepageDraft = { gameId: string; value: string };
type HomepageSave = { gameId: string; url: string; draft: HomepageDraft };

function legacyRetentionDays(): number | null {
  try {
    const raw = localStorage.getItem(LEGACY_BROWSER_STORE_KEY);
    if (!raw) return null;

    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object' || !('state' in parsed)) return null;

    const state = parsed.state;
    if (!state || typeof state !== 'object' || !('retentionDays' in state)) return null;

    const days = state.retentionDays;
    return typeof days === 'number' && Number.isInteger(days) && days >= 1 && days <= 365
      ? days
      : null;
  } catch (error) {
    console.warn('Could not read the legacy browser settings.', error);
    return null;
  }
}

function removeLegacyBrowserStore(): void {
  try {
    localStorage.removeItem(LEGACY_BROWSER_STORE_KEY);
  } catch (error) {
    console.warn('Could not remove the legacy browser settings.', error);
  }
}

export default function BrowserTab() {
  const { t } = useTranslation(['settings', 'common']);
  const queryClient = useQueryClient();
  const activeGameId = useAppStore((state) => state.activeGameId);
  const addToast = useToastStore((state) => state.addToast);
  const [homepageDraft, setHomepageDraft] = useState<HomepageDraft | null>(null);
  const [retentionDraft, setRetentionDraft] = useState<string | null>(null);
  const [cacheCapDraft, setCacheCapDraft] = useState<string | null>(null);

  const homepageQuery = useQuery({
    queryKey: ['browser_homepage', activeGameId],
    queryFn: () => commands.browserGetHomepage(activeGameId!),
    enabled: Boolean(activeGameId),
  });
  const homepageUrl = homepageQuery.data;
  const homepageReady =
    Boolean(activeGameId) && homepageQuery.isSuccess && !homepageQuery.isFetching;
  const activeHomepageDraft = homepageDraft?.gameId === activeGameId ? homepageDraft : null;
  const { data: retentionDays } = useQuery({
    queryKey: ['browser-retention-days'],
    queryFn: async () => {
      const legacyDays = legacyRetentionDays();
      const days = await commands.browserGetRetentionDays(legacyDays);
      removeLegacyBrowserStore();
      return days;
    },
  });

  const { data: maxCacheSizeGb } = useQuery({
    queryKey: ['browser-max-cache-size-gb'],
    queryFn: () => commands.browserGetMaxCacheSizeGb(),
  });

  const setRetentionMutation = useMutation({
    mutationFn: (days: number) => commands.browserSetRetentionDays(days),
    onSuccess: async (_, days) => {
      queryClient.setQueryData(['browser-retention-days'], days);
      setRetentionDraft(null);
      addToast('success', t('settings:browser.retention_success'));
    },
    onError: (err) => {
      addToast('error', t('settings:browser.retention_failed', { error: formatAppError(err) }));
    },
  });

  const setCacheCapMutation = useMutation({
    mutationFn: (maxGb: number) => commands.browserSetMaxCacheSizeGb(maxGb),
    onSuccess: async (savedGb) => {
      queryClient.setQueryData(['browser-max-cache-size-gb'], savedGb);
      setCacheCapDraft(null);
      addToast('success', t('settings:browser.cache_cap_saved'));
    },
    onError: (err) => {
      addToast('error', formatAppError(err));
    },
  });

  const pruneCacheMutation = useMutation({
    mutationFn: () => commands.browserPruneDownloadCache(),
    onSuccess: async (result) => {
      addToast('success', t('settings:browser.cache_pruned', { count: result.deleted_count }));
      await publishQueryScopes(queryClient, ['browserDownloads']);
    },
    onError: (err) => {
      addToast('error', formatAppError(err));
    },
  });

  const saveRetentionDays = () => {
    if (retentionDraft === null) return;
    const parsed = Number(retentionDraft.trim());
    if (!Number.isInteger(parsed) || parsed < 1 || parsed > 365) {
      addToast('error', t('settings:browser.retention_invalid'));
      setRetentionDraft(null);
      return;
    }
    if (parsed !== retentionDays) {
      setRetentionMutation.mutate(parsed);
    } else {
      setRetentionDraft(null);
    }
  };

  const saveCacheCapGb = () => {
    if (cacheCapDraft === null) return;
    const parsed = Number(cacheCapDraft.trim());
    if (!Number.isInteger(parsed) || parsed < 0 || parsed > 500) {
      addToast('error', 'Download cache limit must be a whole number from 0 to 500 GiB.');
      setCacheCapDraft(null);
      return;
    }
    if (parsed !== maxCacheSizeGb) {
      setCacheCapMutation.mutate(parsed);
    } else {
      setCacheCapDraft(null);
    }
  };

  const setHomepageMutation = useMutation({
    mutationFn: ({ gameId, url }: HomepageSave) => commands.browserSetHomepage(gameId, url),
    onSuccess: async (_, { gameId, url, draft }) => {
      const queryKey = ['browser_homepage', gameId];
      await queryClient.cancelQueries({ queryKey, exact: true });
      queryClient.setQueryData(queryKey, url);
      setHomepageDraft((current) => (current === draft ? null : current));
      await publishQueryScopes(queryClient, ['browserHomepage']);
      addToast('success', t('settings:browser.homepage_success'));
    },
    onError: (err) => {
      addToast('error', t('settings:browser.homepage_failed', { error: formatAppError(err) }));
    },
  });

  const clearOldDownloadsMutation = useMutation({
    mutationFn: () => commands.browserClearOldDownloads(),
    onSuccess: async (count) => {
      addToast('success', t('settings:browser.clear_success', { count }));
      await publishQueryScopes(queryClient, ['browserDownloads']);
    },
    onError: (err) => {
      addToast('error', t('settings:browser.clear_failed', { error: formatAppError(err) }));
    },
  });

  const saveHomepage = () => {
    if (!activeGameId || !homepageReady || !activeHomepageDraft) return;
    const url = activeHomepageDraft.value.trim();
    if (!url || url === homepageUrl) {
      setHomepageDraft((current) => (current === activeHomepageDraft ? null : current));
      return;
    }
    setHomepageMutation.mutate({ gameId: activeGameId, url, draft: activeHomepageDraft });
  };

  return (
    <div>
      <SettingsSection id="browser-settings-heading" title={t('settings:browser.title')}>
        <SettingsRow
          label={t('settings:browser.homepage')}
          description={t('settings:browser.homepage_desc')}
          control={
            <div className="flex w-full gap-2 sm:w-96">
              <input
                type="url"
                aria-label={t('settings:browser.homepage')}
                className="input input-bordered input-sm min-w-0 flex-1"
                value={activeHomepageDraft?.value ?? homepageUrl ?? ''}
                onChange={(event) => {
                  if (activeGameId && homepageReady) {
                    setHomepageDraft({ gameId: activeGameId, value: event.target.value });
                  }
                }}
                onBlur={saveHomepage}
                disabled={!homepageReady || setHomepageMutation.isPending}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') {
                    e.currentTarget.blur();
                  }
                }}
              />
              <button
                className="btn btn-outline btn-sm"
                disabled={!homepageReady || setHomepageMutation.isPending}
                onClick={() => {
                  if (!activeGameId || !homepageReady) return;
                  const draft = { gameId: activeGameId, value: DEFAULT_HOMEPAGE };
                  setHomepageDraft(draft);
                  setHomepageMutation.mutate({
                    gameId: activeGameId,
                    url: DEFAULT_HOMEPAGE,
                    draft,
                  });
                }}
              >
                {t('settings:browser.reset')}
              </button>
            </div>
          }
        />
      </SettingsSection>

      <SettingsSection id="browser-storage-heading" title={t('settings:browser.storage_title')}>
        <SettingsRow
          label={t('settings:browser.retention')}
          description={t('settings:browser.retention_desc')}
          control={
            <div className="flex items-center gap-2">
              <input
                type="number"
                min={1}
                max={365}
                step={1}
                aria-label={t('settings:browser.retention')}
                className="input input-bordered input-sm w-24"
                value={retentionDraft ?? (retentionDays !== undefined ? String(retentionDays) : '')}
                disabled={retentionDays === undefined || setRetentionMutation.isPending}
                onChange={(event) => setRetentionDraft(event.target.value)}
                onBlur={saveRetentionDays}
                onKeyDown={(event) => {
                  if (event.key === 'Enter') {
                    event.currentTarget.blur();
                  }
                }}
              />
              <span className="text-xs text-base-content/70">{t('settings:browser.days')}</span>
            </div>
          }
        />
        <SettingsRow
          label={t('settings:browser.cache_cap_label')}
          description={t('settings:browser.cache_cap_desc')}
          control={
            <div className="flex items-center gap-2">
              <input
                type="number"
                min={0}
                max={500}
                step={1}
                aria-label={t('settings:browser.cache_cap_label')}
                className="input input-bordered input-sm w-24"
                value={
                  cacheCapDraft ?? (maxCacheSizeGb !== undefined ? String(maxCacheSizeGb) : '')
                }
                disabled={maxCacheSizeGb === undefined || setCacheCapMutation.isPending}
                onChange={(event) => setCacheCapDraft(event.target.value)}
                onBlur={saveCacheCapGb}
                onKeyDown={(event) => {
                  if (event.key === 'Enter') {
                    event.currentTarget.blur();
                  }
                }}
              />
              <span className="text-xs text-base-content/70">
                {maxCacheSizeGb === 0 ? t('settings:browser.cache_cap_unlimited') : 'GiB'}
              </span>
            </div>
          }
        />
        <SettingsRow
          label={t('settings:browser.prune_cache_now')}
          description={t('settings:browser.cache_cap_desc')}
          control={
            <button
              className="btn btn-outline btn-sm"
              onClick={() => pruneCacheMutation.mutate()}
              disabled={pruneCacheMutation.isPending || maxCacheSizeGb === undefined}
            >
              {t('settings:browser.prune_cache_now')}
            </button>
          }
        />
        <SettingsRow
          label={t('settings:browser.clear_downloads')}
          description={
            retentionDays !== undefined
              ? `Removes finished download entries older than ${retentionDays} day(s) automatically.`
              : t('settings:browser.retention_desc')
          }
          control={
            <button
              className="btn btn-ghost btn-sm gap-2 text-error hover:bg-error/10"
              onClick={() => clearOldDownloadsMutation.mutate()}
              disabled={clearOldDownloadsMutation.isPending || retentionDays === undefined}
            >
              <Trash2 size={15} />
              {clearOldDownloadsMutation.isPending
                ? t('settings:browser.clearing')
                : t('settings:browser.clear_downloads')}
            </button>
          }
        />
      </SettingsSection>
    </div>
  );
}
