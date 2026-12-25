import { useMemo } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { commands, type ModPreferenceUpdateEntry } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { publishQueryInvalidations, publishQueryScopes } from '@/shared/lib/queryRefresh';
import { toast } from '@/shared/ui/toast';

export function useModPreferences(
  gameId: string | null | undefined,
  activePath: string | null | undefined,
  canEdit: boolean,
) {
  const { t } = useTranslation(['preview']);
  const queryClient = useQueryClient();

  const preferencesEnabled =
    Boolean(gameId) &&
    Boolean(activePath) &&
    canEdit &&
    typeof commands.getModPreferences === 'function';

  const preferencesQueryKey = useMemo(
    () => ['modPreferences', gameId ?? null, activePath ?? null] as const,
    [gameId, activePath],
  );

  const preferencesQuery = useQuery({
    queryKey: preferencesQueryKey,
    queryFn: async () => {
      const res = await commands.getModPreferences(gameId!, activePath!);
      return (
        res ?? {
          variables: [],
          key_cycles: [],
          has_user_ini: false,
          user_ini_path: null,
          disable_binding: null,
          unpersisted_count: 0,
          has_orig_backup: false,
          has_stash: false,
          has_live_mirror: false,
        }
      );
    },
    enabled: preferencesEnabled,
    staleTime: 15_000,
  });

  const invalidatePrefs = () => {
    void publishQueryInvalidations(queryClient, [preferencesQueryKey], 'active');
  };

  const onError = (err: unknown) => toast.error(formatAppError(err));

  const savePreferencesMutation = useMutation({
    mutationFn: (entries: ModPreferenceUpdateEntry[]) =>
      commands.updateModPreferences(gameId!, activePath!, entries),
    onSuccess: (count) => {
      invalidatePrefs();
      toast.success(
        t('preview:preferences.saved_toast', {
          count,
          defaultValue: `Updated ${count} variable(s) in d3dx_user.ini`,
        }),
      );
    },
    onError,
  });

  const resetPreferencesMutation = useMutation({
    mutationFn: () => commands.resetModUserIniVarsCmd(gameId!, activePath!),
    onSuccess: (count) => {
      invalidatePrefs();
      toast.info(
        t('preview:preferences.reset_toast', {
          count,
          defaultValue: `Reset ${count} overridden variable(s) back to INI defaults`,
        }),
      );
    },
    onError,
  });

  const purgeOrphansMutation = useMutation({
    mutationFn: () => commands.purgeOrphanedUserIniVarsCmd(gameId!),
    onSuccess: (count) => {
      invalidatePrefs();
      toast.info(
        t('preview:preferences.purge_toast', {
          count,
          defaultValue: `Removed ${count} orphaned d3dx_user.ini entries`,
        }),
      );
    },
    onError,
  });

  const enablePersistMutation = useMutation({
    mutationFn: () => commands.enableModIniPersistCmd(gameId!, activePath!),
    onSuccess: (report) => {
      invalidatePrefs();
      void publishQueryScopes(queryClient, ['previewDetails'], 'active');
      toast.success(t('preview:preferences.remembered_toast', { count: report.updated_vars }));
      if (report.frame_reset_skipped.length > 0) {
        toast.warning(
          t('preview:preferences.frame_reset_skipped', {
            count: report.frame_reset_skipped.length,
          }),
        );
      }
    },
    onError,
  });

  const saveAsIniDefaultMutation = useMutation({
    mutationFn: (entries: ModPreferenceUpdateEntry[]) =>
      commands.saveModPreferencesToIniCmd(gameId!, activePath!, entries),
    onSuccess: (count) => {
      invalidatePrefs();
      void publishQueryScopes(queryClient, ['previewDetails'], 'active');
      toast.success(t('preview:preferences.saved_default_toast', { count }));
    },
    onError,
  });

  const restoreOrigBackupMutation = useMutation({
    mutationFn: () => commands.restoreModIniOrigBackupsCmd(gameId!, activePath!),
    onSuccess: (count) => {
      invalidatePrefs();
      void publishQueryScopes(queryClient, ['previewDetails'], 'active');
      toast.success(t('preview:preferences.restored_orig_toast', { count }));
    },
    onError,
  });

  const stashStateMutation = useMutation({
    mutationFn: () => commands.captureModUserIniStashCmd(gameId!, activePath!, false),
    onSuccess: (report) => {
      if (report && report.captured_vars > 0) {
        invalidatePrefs();
        toast.success(t('preview:preferences.stash_saved', { count: report.captured_vars }));
      } else {
        toast.info(t('preview:preferences.stash_empty'));
      }
    },
    onError,
  });

  const restoreStashMutation = useMutation({
    mutationFn: () => commands.restoreModUserIniStashCmd(gameId!, activePath!),
    onSuccess: (count) => {
      invalidatePrefs();
      toast.success(t('preview:preferences.restore_stash_done', { count }));
    },
    onError,
  });

  const syncLiveMirrorMutation = useMutation({
    mutationFn: async () => {
      const nextEnabled = !preferencesQuery.data?.has_live_mirror;
      const mirrors = await commands.syncModLiveStateHelperCmd(gameId!, activePath!, nextEnabled);
      return { nextEnabled, count: mirrors.length };
    },
    onSuccess: ({ nextEnabled, count }) => {
      invalidatePrefs();
      if (nextEnabled) {
        toast.success(t('preview:preferences.live_mirror_done', { count }));
      } else {
        toast.info(t('preview:preferences.live_mirror_disabled'));
      }
    },
    onError,
  });

  const isSaving =
    savePreferencesMutation.isPending ||
    resetPreferencesMutation.isPending ||
    purgeOrphansMutation.isPending ||
    enablePersistMutation.isPending ||
    saveAsIniDefaultMutation.isPending ||
    restoreOrigBackupMutation.isPending ||
    stashStateMutation.isPending ||
    restoreStashMutation.isPending ||
    syncLiveMirrorMutation.isPending;

  return {
    preferencesEnabled,
    preferencesQueryKey,
    preferencesQuery,
    invalidatePrefs,
    isSaving,
    savePreferencesMutation,
    resetPreferencesMutation,
    purgeOrphansMutation,
    enablePersistMutation,
    saveAsIniDefaultMutation,
    restoreOrigBackupMutation,
    stashStateMutation,
    restoreStashMutation,
    syncLiveMirrorMutation,
  };
}
