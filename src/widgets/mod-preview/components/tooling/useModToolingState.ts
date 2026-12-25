import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { modHealthKeys } from '@/entities/mod';
import { commands } from '@/shared/api/tauri/bindings';
import type {
  AutoVariantPreviewDto,
  AutoVariantRuleDto,
  PackPartSummary,
  QuickIniPatchKind,
  QuickPatchPreviewDto,
  ShaderFixCandidate,
} from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import { publishQueryInvalidations, publishQueryScopes } from '@/shared/lib/queryRefresh';
import { useToastStore } from '@/shared/ui/toast';

export function useModToolingState(gameId: string, folderPath: string) {
  const { t } = useTranslation(['preview', 'common']);
  const queryClient = useQueryClient();
  const addToast = useToastStore((state) => state.addToast);
  const [busy, setBusy] = useState(false);

  const packPartsQuery = useQuery<PackPartSummary[]>({
    queryKey: ['packParts', gameId, folderPath],
    queryFn: () => commands.detectPackPartsCmd(gameId, folderPath),
    staleTime: 15_000,
  });

  const shaderFixesQuery = useQuery<ShaderFixCandidate[]>({
    queryKey: ['shaderFixes', gameId, folderPath],
    queryFn: () => commands.detectModShaderfixesCmd(gameId, folderPath),
    staleTime: 15_000,
  });

  const canListEntries = typeof commands.listFolderEntriesCmd === 'function';
  const folderEntriesQuery = useQuery({
    queryKey: ['modToolingEntries', gameId, folderPath],
    queryFn: () => commands.listFolderEntriesCmd(folderPath, gameId),
    enabled: canListEntries,
    staleTime: 15_000,
  });
  const folderEntries = canListEntries ? folderEntriesQuery.data : undefined;
  const hasMergedIni = folderEntries
    ? folderEntries.some((e) => !e.is_dir && e.name.toLowerCase() === 'merged.ini')
    : true;
  const hasBackups = folderEntries
    ? folderEntries.some((e) => !e.is_dir && e.name.toLowerCase().endsWith('.emmm-backup'))
    : true;

  const [rules, setRules] = useState<AutoVariantRuleDto[]>([
    { library: 'health_bar', operator: '<=', value: '0.5', target_variant: 1 },
  ]);
  const [allowMissing, setAllowMissing] = useState(false);
  const [variantPreview, setVariantPreview] = useState<AutoVariantPreviewDto | null>(null);

  const [outlineValue, setOutlineValue] = useState('0.5');
  const [transparencyValue, setTransparencyValue] = useState('0.5');
  const [animStart, setAnimStart] = useState('0');
  const [animEnd, setAnimEnd] = useState('60');
  const [animFps, setAnimFps] = useState('30');
  const [animDisableMerged, setAnimDisableMerged] = useState(true);
  const [animPreviewIni, setAnimPreviewIni] = useState<string | null>(null);
  const [patchPreview, setPatchPreview] = useState<QuickPatchPreviewDto | null>(null);

  const invalidateModState = async () => {
    await Promise.all([
      publishQueryInvalidations(
        queryClient,
        [
          modHealthKeys.report(gameId, folderPath),
          ['modPreferences', gameId, folderPath],
          ['modToolingEntries', gameId, folderPath],
        ],
        'active',
      ),
      publishQueryScopes(queryClient, ['previewDetails'], 'active'),
    ]);
  };

  const runBusy = async (task: () => Promise<void>, onError?: (err: unknown) => string) => {
    setBusy(true);
    try {
      await task();
    } catch (error) {
      addToast('error', onError ? onError(error) : formatAppError(error));
    } finally {
      setBusy(false);
    }
  };

  const handleTogglePackPart = (part: PackPartSummary) =>
    runBusy(
      async () => {
        const opId = `pack-part-${crypto.randomUUID()}`;
        await commands.bulkToggleMods(
          gameId,
          [part.path],
          !part.is_enabled,
          opId,
          null,
          null,
          null,
        );
        await Promise.all([packPartsQuery.refetch(), invalidateModState()]);
      },
      (error) => t('common:pack_parts.toggle_failed', { error: formatAppError(error) }),
    );

  const handleInstallShaderFixes = (allowOverwrite: boolean) =>
    runBusy(async () => {
      const report = await commands.installModShaderfixesCmd(
        gameId,
        folderPath,
        folderPath,
        allowOverwrite,
      );
      addToast(
        'success',
        t('common:shaderfixes.installed_summary', {
          installed: report.installed_count,
          identical: report.skipped_identical,
          conflicts: report.skipped_conflicts,
        }),
      );
      await shaderFixesQuery.refetch();
    });

  const handleUninstallShaderFixes = () =>
    runBusy(async () => {
      const report = await commands.uninstallModShaderfixesCmd(gameId, folderPath);
      addToast(
        'info',
        t('common:shaderfixes.uninstalled_summary', {
          removed: report.removed_count,
          retained: report.retained_shared.length + report.retained_modified.length,
        }),
      );
      await shaderFixesQuery.refetch();
    });

  const handleVariantPreview = () =>
    runBusy(async () => {
      setVariantPreview(await commands.previewAutoVariant(gameId, rules));
    });

  const handleVariantApply = () =>
    runBusy(async () => {
      const res = await commands.applyAutoVariant(gameId, folderPath, rules, allowMissing);
      setVariantPreview(res);
      await invalidateModState();
      addToast('success', t('preview:mod_tooling.variant_applied', { file: res.target_file }));
    });

  const handleVariantRemove = () =>
    runBusy(async () => {
      const removed = await commands.removeAutoVariant(gameId, folderPath);
      setVariantPreview(null);
      if (removed) await invalidateModState();
      addToast(
        'info',
        removed
          ? t('preview:mod_tooling.variant_removed')
          : t('preview:mod_tooling.variant_absent'),
      );
    });

  const patchValueFor = (kind: QuickIniPatchKind) =>
    kind === 'outline_thickness'
      ? outlineValue
      : kind === 'transparency'
        ? transparencyValue
        : null;

  const handlePatchPreview = (kind: QuickIniPatchKind) =>
    runBusy(async () => {
      setPatchPreview(
        await commands.previewQuickIniPatch(gameId, folderPath, kind, patchValueFor(kind)),
      );
    });

  const handlePatchApply = async () => {
    if (!patchPreview) return;
    await runBusy(async () => {
      const res = await commands.applyQuickIniPatch(
        gameId,
        folderPath,
        patchPreview.kind,
        patchValueFor(patchPreview.kind),
      );
      await invalidateModState();
      addToast(
        'success',
        t('preview:mod_tooling.patch_applied', { count: res.patched_files.length }),
      );
      setPatchPreview(null);
    });
  };

  const handlePatchRestore = () =>
    runBusy(async () => {
      const restored = await commands.restoreQuickIniPatch(gameId, folderPath);
      if (restored.length > 0) await invalidateModState();
      addToast('success', t('preview:mod_tooling.patch_restored', { count: restored.length }));
    });

  const handleAnimPreview = () =>
    runBusy(async () => {
      const res = await commands.previewAnimationController(
        gameId,
        folderPath,
        Number(animStart) || 0,
        Number(animEnd) || 0,
        Number(animFps) || 30,
      );
      setAnimPreviewIni(res.preview_ini);
    });

  const handleAnimApply = () =>
    runBusy(async () => {
      const res = await commands.applyAnimationController(
        gameId,
        folderPath,
        Number(animStart) || 0,
        Number(animEnd) || 0,
        Number(animFps) || 30,
        animDisableMerged,
      );
      await invalidateModState();
      setAnimPreviewIni(null);
      addToast('success', t('preview:mod_tooling.anim_applied', { file: res.output_file }));
    });

  return {
    busy,
    packParts: packPartsQuery.data ?? [],
    shaderFixes: shaderFixesQuery.data ?? [],
    hasMergedIni,
    hasBackups,
    rules,
    setRules,
    allowMissing,
    setAllowMissing,
    variantPreview,
    outlineValue,
    setOutlineValue,
    transparencyValue,
    setTransparencyValue,
    animStart,
    setAnimStart,
    animEnd,
    setAnimEnd,
    animFps,
    setAnimFps,
    animDisableMerged,
    setAnimDisableMerged,
    animPreviewIni,
    patchPreview,
    invalidateModState,
    handleTogglePackPart,
    handleInstallShaderFixes,
    handleUninstallShaderFixes,
    handleVariantPreview,
    handleVariantApply,
    handleVariantRemove,
    handlePatchPreview,
    handlePatchApply,
    handlePatchRestore,
    handleAnimPreview,
    handleAnimApply,
  };
}
