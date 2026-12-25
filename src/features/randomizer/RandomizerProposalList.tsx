import { CheckSquare, RefreshCw, Square } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { RandomModProposal } from '../../shared/api/tauri/bindings';
import { ModThumbnail } from '@/entities/mod';
import { categoryLabel, proposalSlotKey } from './randomizerHelpers';

interface RandomizerProposalListProps {
  gameId: string;
  proposals: RandomModProposal[];
  lockedSlotKeys: ReadonlySet<string>;
  selectedModIds: ReadonlySet<string>;
  applying: boolean;
  reviewing: boolean;
  onToggleSelection: (proposal: RandomModProposal) => void;
  onToggleKeepCurrent: (proposal: RandomModProposal) => void;
}

export function RandomizerProposalList({
  gameId,
  proposals,
  lockedSlotKeys,
  selectedModIds,
  applying,
  reviewing,
  onToggleSelection,
  onToggleKeepCurrent,
}: RandomizerProposalListProps) {
  const { t } = useTranslation('collections');

  if (proposals.length === 0) {
    return (
      <div className="flex h-full min-h-70 flex-col items-center justify-center gap-3 px-6 py-10 text-center">
        <RefreshCw size={44} className="text-base-content/15" aria-hidden="true" />
        <p className="max-w-sm text-sm text-base-content/60">{t('randomizer.empty_desc')}</p>
      </div>
    );
  }

  return (
    <>
      {proposals.map((proposal) => {
        const slotKey = proposalSlotKey(proposal);
        const isLocked = lockedSlotKeys.has(slotKey);
        const isSelected = !isLocked && selectedModIds.has(proposal.mod_id);
        return (
          <div
            key={`${slotKey}::${proposal.mod_id}`}
            className={`flex cursor-pointer items-center gap-4 rounded-xl border p-3 transition-[background-color,border-color,opacity] duration-150 ${
              isSelected
                ? 'bg-primary/10 border-primary/30'
                : 'bg-base-100 border-base-300 opacity-60 hover:opacity-100'
            }`}
            onClick={() => onToggleSelection(proposal)}
          >
            <div className="text-primary mt-1">
              {isSelected ? <CheckSquare size={20} /> : <Square size={20} />}
            </div>

            <ModThumbnail
              gameId={gameId}
              thumbnailSrc={proposal.thumbnail_path ?? null}
              sizeClassName="size-10"
            />

            <div className="flex-1 min-w-0">
              <div className="flex items-center gap-2 mb-1 min-w-0">
                <p className="truncate text-sm font-medium text-base-content">
                  {proposal.object_name}
                </p>
                {proposal.target_skin && (
                  <span className="badge badge-xs badge-ghost shrink-0 max-w-28 truncate">
                    {proposal.target_skin}
                  </span>
                )}
                <span className="badge badge-outline badge-xs shrink-0">
                  {categoryLabel(proposal.object_type, t)}
                </span>
                <span className="badge badge-ghost badge-xs shrink-0">
                  {proposal.mode === 'exclusive'
                    ? t('randomizer.mode_exclusive')
                    : t('randomizer.mode_additive')}
                </span>
              </div>
              <h4
                className="font-semibold text-sm truncate"
                title={proposal.is_vanilla ? t('randomizer.vanilla_name') : proposal.name}
              >
                {proposal.is_vanilla ? t('randomizer.vanilla_name') : proposal.name}
              </h4>
              {proposal.active_mod_names.length > 0 && (
                <p className="text-xs opacity-60 truncate">
                  {t('randomizer.current_mods', {
                    names: proposal.active_mod_names.join(', '),
                  })}
                </p>
              )}
            </div>
            {proposal.active_mod_names.length > 0 && (
              <button
                type="button"
                className={`btn btn-xs ${isLocked ? 'btn-outline' : 'btn-ghost'}`}
                onClick={(event) => {
                  event.stopPropagation();
                  onToggleKeepCurrent(proposal);
                }}
                disabled={applying || reviewing}
              >
                {isLocked ? t('randomizer.keeping_current') : t('randomizer.keep_current')}
              </button>
            )}
          </div>
        );
      })}
    </>
  );
}
