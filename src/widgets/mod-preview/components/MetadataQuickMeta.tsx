import { useState } from 'react';
import { Shield } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { publishQueryScopes } from '@/shared/lib/queryRefresh';
import { toast } from '@/shared/ui/toast';

interface MetadataQuickMetaProps {
  gameId: string;
  activePath: string;
  canEdit: boolean;
}

export function MetadataQuickMeta({ gameId, activePath, canEdit }: MetadataQuickMetaProps) {
  const { t } = useTranslation(['preview']);
  const queryClient = useQueryClient();
  const [isSavingQuickMeta, setIsSavingQuickMeta] = useState(false);

  const quickMetaQuery = useQuery({
    queryKey: ['mod-quick-meta', gameId, activePath],
    queryFn: async () => {
      if (typeof commands.getModQuickMetaCmd !== 'function') {
        return null;
      }
      const meta = await commands.getModQuickMetaCmd(gameId, activePath);
      return meta ?? null;
    },
    enabled: Boolean(gameId && activePath && typeof commands.getModQuickMetaCmd === 'function'),
    staleTime: 60_000,
    retry: false,
  });
  const nsfwState = quickMetaQuery.data?.nsfw_override ?? 'auto';
  const isLoadingMeta = quickMetaQuery.isLoading;

  const handleNsfwOverrideChange = async (next: 'auto' | 'sfw' | 'nsfw') => {
    if (typeof commands.setModNsfwOverrideCmd !== 'function') return;
    setIsSavingQuickMeta(true);
    try {
      await commands.setModNsfwOverrideCmd(gameId, activePath, next);
      queryClient.setQueryData(
        ['mod-quick-meta', gameId, activePath],
        (prev: typeof quickMetaQuery.data) => ({
          personal_note: prev?.personal_note ?? null,
          is_safe: next === 'sfw' ? true : next === 'nsfw' ? false : (prev?.is_safe ?? true),
          nsfw_override: next,
        }),
      );
      void publishQueryScopes(queryClient, ['workspaceViewModel', 'previewDetails'], 'active');
      toast.success(t('preview:metadata.nsfw_override_saved', 'Updated safety override'));
    } catch (error) {
      toast.error(formatAppError(error));
    } finally {
      setIsSavingQuickMeta(false);
    }
  };

  return (
    <label className="inline-flex items-center gap-1.5 rounded-md border border-base-content/12 bg-base-200/40 px-2 py-0.5 text-xs text-base-content/75 transition-colors hover:border-base-content/25">
      <Shield size={12} className="shrink-0 text-base-content/55" aria-hidden="true" />
      <select
        aria-label={t('preview:metadata.nsfw_override_label', 'Safety')}
        className="cursor-pointer bg-transparent pr-1 text-xs font-medium text-base-content outline-none"
        disabled={!canEdit || isLoadingMeta || isSavingQuickMeta}
        value={nsfwState}
        onChange={(e) => {
          void handleNsfwOverrideChange(e.target.value as 'auto' | 'sfw' | 'nsfw');
        }}
      >
        <option value="auto" className="bg-base-100 text-base-content">
          {t('preview:metadata.nsfw_auto_short', 'Auto')}
        </option>
        <option value="sfw" className="bg-base-100 text-base-content">
          {t('preview:metadata.nsfw_sfw', 'Force SFW')}
        </option>
        <option value="nsfw" className="bg-base-100 text-base-content">
          {t('preview:metadata.nsfw_nsfw', 'Force NSFW')}
        </option>
      </select>
    </label>
  );
}
