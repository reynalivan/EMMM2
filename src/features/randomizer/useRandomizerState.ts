import { useCallback, useEffect, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '@/app/store';
import {
  applyRuntimeEffects,
  buildWorkspacePathRewritesDescriptor,
} from '@/features/workspace-runtime/@x/randomizer';
import {
  commands,
  type RandomizerSafetyFilter,
  type RandomizerScope,
  type RandomModProposal,
  type RandomizedLoadoutPreview,
  type StableCategory,
} from '../../shared/api/tauri/bindings';
import { formatAppError } from '../../shared/lib/appError';
import { publishRuntimeDescriptor } from '@/shared/lib/queryRefresh';
import { toast } from '@/shared/ui/toast';
import {
  buildBackupCollectionName,
  buildRandomizerRefreshDescriptor,
  defaultScope,
  lockedObjectIds,
  proposalSlotKey,
} from './randomizerHelpers';

export function useRandomizerState(open: boolean, gameId: string, onClose: () => void) {
  const { t } = useTranslation('collections');
  const queryClient = useQueryClient();
  const safetyFilter = useAppStore((state) => state.safetyFilter);

  const [proposals, setProposals] = useState<RandomModProposal[]>([]);
  const [selectedModIds, setSelectedModIds] = useState<Set<string>>(new Set());
  const [loading, setLoading] = useState(false);
  const [applying, setApplying] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [backupEnabled, setBackupEnabled] = useState(true);
  const [backupName, setBackupName] = useState(buildBackupCollectionName);
  const [hasUnsavedRuntime, setHasUnsavedRuntime] = useState<boolean | null>(null);
  const [runtimeStateError, setRuntimeStateError] = useState<string | null>(null);
  const [scope, setScope] = useState<RandomizerScope>(defaultScope);
  const [includeVanillaChance, setIncludeVanillaChance] = useState(false);
  const [rolledScope, setRolledScope] = useState<RandomizerScope | null>(null);
  const [rolledSafetyFilter, setRolledSafetyFilter] = useState<RandomizerSafetyFilter | null>(null);
  const [lockedSlotKeys, setLockedSlotKeys] = useState<Set<string>>(new Set());
  const [preview, setPreview] = useState<RandomizedLoadoutPreview | null>(null);
  const [reviewing, setReviewing] = useState(false);
  const [warningsAcknowledged, setWarningsAcknowledged] = useState(false);

  const sessionRef = useRef(0);
  const rollRevisionRef = useRef(0);
  const previewRevisionRef = useRef(0);
  const recentModIdsRef = useRef<Record<string, string[]>>({});

  const selectableProposals = proposals.filter(
    (proposal) => !lockedSlotKeys.has(proposalSlotKey(proposal)),
  );
  const selectedProposals = selectableProposals.filter((proposal) =>
    selectedModIds.has(proposal.mod_id),
  );

  const invalidatePreview = useCallback(() => {
    previewRevisionRef.current += 1;
    setPreview(null);
    setReviewing(false);
    setWarningsAcknowledged(false);
  }, []);

  const handleRoll = useCallback(async () => {
    const session = sessionRef.current;
    const revision = ++rollRevisionRef.current;
    const requestedScope = {
      categories: [...scope.categories],
      include_unclassified: scope.include_unclassified,
    };
    const requestedSafetyFilter = safetyFilter;
    setLoading(true);
    setError(null);
    invalidatePreview();

    try {
      const res = await commands.suggestRandomMods({
        game_id: gameId,
        safety_filter: requestedSafetyFilter,
        scope: requestedScope,
        recent_mod_ids_by_object: recentModIdsRef.current,
        excluded_object_ids: lockedObjectIds(lockedSlotKeys),
        include_vanilla_chance: includeVanillaChance,
      });
      if (sessionRef.current !== session || rollRevisionRef.current !== revision) {
        return;
      }
      if (res && res.length > 0) {
        setProposals(res);
        setRolledScope(requestedScope);
        setRolledSafetyFilter(requestedSafetyFilter);
        setSelectedModIds(
          new Set(
            res
              .filter((proposal) => !lockedSlotKeys.has(proposalSlotKey(proposal)))
              .map((proposal) => proposal.mod_id),
          ),
        );
        const nextRecent = { ...recentModIdsRef.current };
        for (const proposal of res) {
          if (proposal.is_vanilla) continue;
          nextRecent[proposal.object_id] = [
            proposal.mod_id,
            ...(nextRecent[proposal.object_id] ?? []).filter((id) => id !== proposal.mod_id),
          ].slice(0, 3);
        }
        recentModIdsRef.current = nextRecent;
      } else {
        setProposals([]);
        setRolledScope(null);
        setRolledSafetyFilter(null);
        setError(t('randomizer.no_eligible'));
      }
    } catch (e) {
      if (sessionRef.current === session && rollRevisionRef.current === revision) {
        setError(formatAppError(e));
      }
    } finally {
      if (sessionRef.current === session && rollRevisionRef.current === revision) {
        setLoading(false);
      }
    }
  }, [gameId, includeVanillaChance, invalidatePreview, lockedSlotKeys, safetyFilter, scope, t]);

  useEffect(() => {
    sessionRef.current += 1;
    rollRevisionRef.current += 1;
    setProposals([]);
    setSelectedModIds(new Set());
    setLoading(false);
    setApplying(false);
    setError(null);
    setBackupEnabled(true);
    setBackupName(buildBackupCollectionName());
    setHasUnsavedRuntime(null);
    setRuntimeStateError(null);
    setScope(defaultScope());
    setRolledScope(null);
    setRolledSafetyFilter(null);
    setLockedSlotKeys(new Set());
    invalidatePreview();
    recentModIdsRef.current = {};
  }, [gameId, invalidatePreview, open]);

  useEffect(() => {
    if (!open) return;
    rollRevisionRef.current += 1;
    setLoading(false);
    setProposals([]);
    setSelectedModIds(new Set());
    setRolledScope(null);
    setRolledSafetyFilter(null);
    setLockedSlotKeys(new Set());
    invalidatePreview();
    setError(null);
  }, [invalidatePreview, open, safetyFilter, scope]);

  const loadRuntimeState = useCallback(() => {
    const session = sessionRef.current;
    setRuntimeStateError(null);
    void commands
      .getCollectionRuntimeState(gameId)
      .then((runtime) => {
        if (sessionRef.current === session) {
          setHasUnsavedRuntime(runtime.is_dirty);
        }
      })
      .catch((err) => {
        if (sessionRef.current === session) {
          setHasUnsavedRuntime(null);
          setRuntimeStateError(formatAppError(err));
        }
      });
  }, [gameId]);

  useEffect(() => {
    if (!open) return;
    loadRuntimeState();
  }, [loadRuntimeState, open]);

  useEffect(
    () => () => {
      sessionRef.current += 1;
    },
    [],
  );

  const toggleSelection = (proposal: RandomModProposal) => {
    if (lockedSlotKeys.has(proposalSlotKey(proposal)) || applying) return;
    const next = new Set(selectedModIds);
    if (next.has(proposal.mod_id)) next.delete(proposal.mod_id);
    else next.add(proposal.mod_id);
    setSelectedModIds(next);
    invalidatePreview();
  };

  const toggleAll = () => {
    if (applying) return;
    if (selectedProposals.length === selectableProposals.length) {
      setSelectedModIds(new Set());
    } else {
      setSelectedModIds(new Set(selectableProposals.map((proposal) => proposal.mod_id)));
    }
    invalidatePreview();
  };

  const toggleKeepCurrent = (proposal: RandomModProposal) => {
    if (applying) return;
    const slotKey = proposalSlotKey(proposal);
    const isCurrentlyLocked = lockedSlotKeys.has(slotKey);
    setLockedSlotKeys((current) => {
      const next = new Set(current);
      if (isCurrentlyLocked) next.delete(slotKey);
      else next.add(slotKey);
      return next;
    });
    setSelectedModIds((current) => {
      const next = new Set(current);
      if (isCurrentlyLocked) next.add(proposal.mod_id);
      else next.delete(proposal.mod_id);
      return next;
    });
    invalidatePreview();
  };

  const toggleScopeCategory = (category: StableCategory) => {
    setScope((current) => ({
      ...current,
      categories: current.categories.includes(category)
        ? current.categories.filter((value) => value !== category)
        : [...current.categories, category],
    }));
  };

  const handleReview = async () => {
    if (selectedProposals.length === 0 || !rolledScope || !rolledSafetyFilter) return;
    const session = sessionRef.current;
    const revision = ++previewRevisionRef.current;
    setReviewing(true);
    setError(null);
    try {
      const result = await commands.previewRandomizedLoadout({
        game_id: gameId,
        mod_ids: selectedProposals.filter((p) => !p.is_vanilla).map((p) => p.mod_id),
        vanilla_object_ids: selectedProposals.filter((p) => p.is_vanilla).map((p) => p.object_id),
        safety_filter: rolledSafetyFilter,
        scope: rolledScope,
      });
      if (sessionRef.current === session && previewRevisionRef.current === revision) {
        setPreview(result);
        setWarningsAcknowledged(false);
      }
    } catch (e) {
      if (sessionRef.current === session && previewRevisionRef.current === revision) {
        setError(formatAppError(e));
      }
    } finally {
      if (sessionRef.current === session && previewRevisionRef.current === revision) {
        setReviewing(false);
      }
    }
  };

  const handleApply = async () => {
    if (selectedProposals.length === 0 || !rolledScope || !rolledSafetyFilter || !preview) return;
    if (
      (preview.unsafe_mod_names.length > 0 || preview.runtime_conflicts.length > 0) &&
      !warningsAcknowledged
    ) {
      return;
    }
    const session = sessionRef.current;
    setApplying(true);
    setError(null);
    try {
      const result = await commands.applyRandomizedLoadout({
        game_id: gameId,
        mod_ids: selectedProposals.filter((p) => !p.is_vanilla).map((p) => p.mod_id),
        vanilla_object_ids: selectedProposals.filter((p) => p.is_vanilla).map((p) => p.object_id),
        safety_filter: rolledSafetyFilter,
        scope: rolledScope,
        preview_fingerprint: preview.fingerprint,
        backup:
          backupEnabled && hasUnsavedRuntime === true
            ? { collection_name: backupName.trim() }
            : null,
      });
      applyRuntimeEffects(
        queryClient,
        buildWorkspacePathRewritesDescriptor(result.impact.rewrites, []),
      );
      await publishRuntimeDescriptor(
        queryClient,
        buildRandomizerRefreshDescriptor(result.impact),
        'active',
      );
      if (result.backup) {
        toast.success(
          result.backup.reused
            ? t('randomizer.backup_reused', { name: result.backup.collection_name })
            : t('randomizer.backup_created', { name: result.backup.collection_name }),
        );
      }
      if (result.history_warning) toast.error(result.history_warning);
      if (sessionRef.current === session) onClose();
    } catch (e) {
      if (sessionRef.current === session) setError(formatAppError(e));
    } finally {
      if (sessionRef.current === session) setApplying(false);
    }
  };

  return {
    proposals,
    selectedModIds,
    selectableProposals,
    selectedProposals,
    loading,
    applying,
    error,
    backupEnabled,
    setBackupEnabled,
    backupName,
    setBackupName,
    hasUnsavedRuntime,
    runtimeStateError,
    retryRuntimeState: loadRuntimeState,
    scope,
    setScope,
    includeVanillaChance,
    setIncludeVanillaChance,
    rolledScope,
    rolledSafetyFilter,
    lockedSlotKeys,
    preview,
    reviewing,
    warningsAcknowledged,
    setWarningsAcknowledged,
    invalidatePreview,
    handleRoll,
    toggleSelection,
    toggleAll,
    toggleKeepCurrent,
    toggleScopeCategory,
    handleReview,
    handleApply,
  };
}
