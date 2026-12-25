import { useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '@/app/store';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { useToastStore } from '@/shared/ui/toast';
import { SettingsSection } from '../SettingsLayout';

interface MaintenanceCachesSectionProps {
  isProcessing: boolean;
  onClearAllCaches: () => void;
}

export function MaintenanceCachesSection({
  isProcessing,
  onClearAllCaches,
}: MaintenanceCachesSectionProps) {
  const { t } = useTranslation(['settings']);
  const addToast = useToastStore((state) => state.addToast);
  const activeGameId = useAppStore((state) => state.activeGameId);
  const [isClearingHashes, setIsClearingHashes] = useState(false);

  const {
    data: hashStats,
    isError: hashStatsError,
    error: hashStatsErrorObj,
    refetch,
  } = useQuery({
    queryKey: ['learned-hash-stats', activeGameId],
    queryFn: () => commands.getLearnedHashStatsCmd(activeGameId!),
    enabled: Boolean(activeGameId),
    retry: false,
  });

  const learnedHashCount = hashStats?.count ?? 0;

  const handleClearLearnedHashes = async () => {
    if (!activeGameId) return;
    setIsClearingHashes(true);
    try {
      const count = await commands.clearLearnedObjectHashesCmd(activeGameId);
      addToast('success', t('settings:maintenance.learned_hashes_cleared', { count }));
      await refetch();
    } catch (e) {
      console.error(e);
      addToast(
        'error',
        t('settings:maintenance.learned_hashes_failed', { error: formatAppError(e) }),
      );
    } finally {
      setIsClearingHashes(false);
    }
  };

  return (
    <SettingsSection
      id="caches-heading"
      title={t('settings:maintenance.caches_title', 'Caches')}
      description="Clear cached thumbnails, translation entries, or learned object hashes."
      action={
        <button
          type="button"
          className="btn btn-outline btn-sm shrink-0 whitespace-nowrap"
          onClick={onClearAllCaches}
          disabled={isProcessing}
        >
          {t('settings:maintenance.clear_app_caches', 'Clear App Caches')}
        </button>
      }
    >
      {activeGameId && (
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-base-300 bg-base-100/60 px-3 py-2 text-xs text-base-content/70">
          <div className="flex items-center gap-2">
            <span className="font-medium text-base-content">
              {t('settings:maintenance.learned_hashes_title')}
            </span>
            {hashStatsError ? (
              <span className="text-error" role="alert">
                {formatAppError(hashStatsErrorObj)}
              </span>
            ) : (
              <span className="tabular-nums text-base-content/60">
                {t('settings:maintenance.learned_hashes_count', { count: learnedHashCount })}
              </span>
            )}
          </div>
          {hashStatsError ? (
            <button
              type="button"
              className="btn btn-ghost btn-xs shrink-0 whitespace-nowrap text-error"
              onClick={() => void refetch()}
              disabled={isProcessing}
            >
              {t('common:actions.retry', 'Retry')}
            </button>
          ) : (
            <button
              type="button"
              className="btn btn-ghost btn-xs shrink-0 whitespace-nowrap"
              onClick={() => void handleClearLearnedHashes()}
              disabled={isProcessing || isClearingHashes || learnedHashCount === 0}
            >
              {t('settings:maintenance.learned_hashes_clear')}
            </button>
          )}
        </div>
      )}
    </SettingsSection>
  );
}
