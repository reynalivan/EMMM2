import { useEffect, useRef, useState } from 'react';
import { GitCompareArrows, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { CollectionSummary } from '@/entities/collection';
import { commands } from '@/shared/api/tauri/bindings';
import type { CollectionPresetDiffDto } from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';

interface CompareCollectionsPanelProps {
  currentCollectionId: string;
  collections: CollectionSummary[];
  onClose: () => void;
}

export function CompareCollectionsPanel({
  currentCollectionId,
  collections,
  onClose,
}: CompareCollectionsPanelProps) {
  const { t } = useTranslation(['collections', 'common']);
  const peers = collections.filter((c) => c.id !== currentCollectionId);
  const firstPeerId = peers[0]?.id ?? '';
  const [targetId, setTargetId] = useState<string>(firstPeerId);
  const [diff, setDiff] = useState<CollectionPresetDiffDto | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const requestSeqRef = useRef(0);

  const handleCompare = async (nextTargetId: string) => {
    const seq = ++requestSeqRef.current;
    setTargetId(nextTargetId);
    setError(null);
    if (!nextTargetId || typeof commands.diffCollectionPresetsCmd !== 'function') {
      setDiff(null);
      setLoading(false);
      return;
    }
    setLoading(true);
    try {
      const result = await commands.diffCollectionPresetsCmd(currentCollectionId, nextTargetId);
      if (requestSeqRef.current !== seq) return;
      setDiff(result);
    } catch (err) {
      if (requestSeqRef.current !== seq) return;
      setError(formatAppError(err));
      setDiff(null);
    } finally {
      if (requestSeqRef.current === seq) {
        setLoading(false);
      }
    }
  };

  const targetStillValid = Boolean(targetId) && peers.some((p) => p.id === targetId);

  useEffect(() => {
    if (!firstPeerId) {
      requestSeqRef.current += 1;
      setTargetId('');
      setDiff(null);
      setError(null);
      setLoading(false);
      return;
    }
    const nextTargetId = targetStillValid ? targetId : firstPeerId;
    void handleCompare(nextTargetId);
    // Re-run when the selected collection or available peer list changes.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [currentCollectionId, firstPeerId, targetStillValid]);

  useEffect(() => {
    return () => {
      requestSeqRef.current += 1;
    };
  }, []);

  const totalChanges = diff
    ? diff.added_mods.length +
      diff.removed_mods.length +
      diff.state_changes.length +
      diff.ini_var_changes.length
    : 0;

  return (
    <div className="border-b border-base-content/10 bg-base-200/40 px-4 py-3 text-xs space-y-2">
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-1.5 font-medium text-base-content/85">
          <GitCompareArrows size={14} className="text-primary" aria-hidden="true" />
          <span>{t('collections:compare.title', 'Compare with Collection')}</span>
        </div>
        <button
          type="button"
          className="btn btn-ghost btn-xs btn-square"
          aria-label={t('common:actions.close', 'Close')}
          onClick={onClose}
        >
          <X size={13} />
        </button>
      </div>

      {peers.length === 0 ? (
        <p className="text-[11px] text-base-content/55">
          {t('collections:compare.no_peers', 'Create another collection to compare differences.')}
        </p>
      ) : (
        <div className="flex items-center gap-2">
          <select
            aria-label={t('collections:compare.select_label', 'Target collection')}
            className="select select-bordered select-xs flex-1"
            value={targetId}
            onChange={(e) => void handleCompare(e.target.value)}
          >
            {peers.map((peer) => (
              <option key={peer.id} value={peer.id}>
                {peer.name}
              </option>
            ))}
          </select>
          {loading && <span className="loading loading-spinner loading-xs text-primary shrink-0" />}
        </div>
      )}

      {error && <p className="text-[11px] text-error">{error}</p>}

      {diff && (
        <div className="max-h-48 overflow-y-auto rounded-lg border border-base-content/10 bg-base-100/70 p-2 space-y-2">
          {totalChanges === 0 ? (
            <p className="text-[11px] text-success">
              {t('collections:compare.identical', 'Both collections contain the exact same mods.')}
            </p>
          ) : (
            <>
              {diff.added_mods.length > 0 && (
                <div>
                  <div className="mb-1 text-[10px] font-semibold uppercase text-success">
                    {t('collections:compare.added', {
                      count: diff.added_mods.length,
                      defaultValue: `+${diff.added_mods.length} only in target`,
                    })}
                  </div>
                  <ul className="space-y-0.5 text-[11px]">
                    {diff.added_mods.map((m) => (
                      <li key={m.mod_key} className="truncate font-mono">
                        + {m.mod_name}
                      </li>
                    ))}
                  </ul>
                </div>
              )}
              {diff.removed_mods.length > 0 && (
                <div>
                  <div className="mb-1 text-[10px] font-semibold uppercase text-error">
                    {t('collections:compare.removed', {
                      count: diff.removed_mods.length,
                      defaultValue: `-${diff.removed_mods.length} only in current`,
                    })}
                  </div>
                  <ul className="space-y-0.5 text-[11px]">
                    {diff.removed_mods.map((m) => (
                      <li key={m.mod_key} className="truncate font-mono">
                        - {m.mod_name}
                      </li>
                    ))}
                  </ul>
                </div>
              )}
              {diff.state_changes.length > 0 && (
                <div>
                  <div className="mb-1 text-[10px] font-semibold uppercase text-warning">
                    {t('collections:compare.state_changes', {
                      count: diff.state_changes.length,
                      defaultValue: `${diff.state_changes.length} state changes`,
                    })}
                  </div>
                  <ul className="space-y-0.5 text-[11px]">
                    {diff.state_changes.map((change) => (
                      <li key={change.mod_key} className="truncate font-mono">
                        ~ {change.mod_name} ({change.source_enabled ? 'on' : 'off'} →{' '}
                        {change.target_enabled ? 'on' : 'off'})
                      </li>
                    ))}
                  </ul>
                </div>
              )}
              {diff.ini_var_changes.length > 0 && (
                <div>
                  <div className="mb-1 text-[10px] font-semibold uppercase text-info">
                    {t('collections:compare.ini_changes', {
                      count: diff.ini_var_changes.length,
                      defaultValue: `${diff.ini_var_changes.length} INI changes`,
                    })}
                  </div>
                  <ul className="space-y-0.5 text-[11px]">
                    {diff.ini_var_changes.map((change) => (
                      <li key={change.key} className="truncate font-mono">
                        ~ {change.key}: {change.source_value ?? 'unset'} →{' '}
                        {change.target_value ?? 'unset'}
                      </li>
                    ))}
                  </ul>
                </div>
              )}
            </>
          )}
        </div>
      )}
    </div>
  );
}
