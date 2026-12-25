import { useEffect, useRef, useState } from 'react';
import { Pencil, Plus } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { MetadataDescription } from './MetadataDescription';
import { MetadataReadmeFallback } from './MetadataReadmeFallback';
import { MetadataGameBananaLink } from './MetadataGameBananaLink';
import { MetadataQuickMeta } from './MetadataQuickMeta';
import { MetadataTargetSkinSelect } from './MetadataTargetSkinSelect';
import { useTargetSkinState } from '../hooks/useTargetSkinState';

interface MetadataSectionProps {
  gameId?: string | null;
  modId?: string | null;
  ownerObjectId?: string | null;
  targetSkin?: string | null;
  targetSkinSource?: string | null;
  isEditing: boolean;
  onEditingChange: (isEditing: boolean) => void;
  activePath: string | null;
  authorDraft: string;
  descriptionDraft: string;
  metadataDirty: boolean;
  canEdit?: boolean;
  hideDescription?: boolean;
  onAuthorChange: (value: string) => void;
  onDescriptionChange: (value: string) => void;
  onDiscard: () => void;
}

export default function MetadataSection({
  gameId = null,
  modId = null,
  ownerObjectId = null,
  targetSkin = null,
  targetSkinSource = null,
  isEditing,
  onEditingChange,
  activePath,
  authorDraft,
  descriptionDraft,
  metadataDirty,
  canEdit = true,
  hideDescription = false,
  onAuthorChange,
  onDescriptionChange,
  onDiscard,
}: MetadataSectionProps) {
  const { t } = useTranslation(['preview']);
  const [showSavedStatus, setShowSavedStatus] = useState(false);
  const prevDirty = useRef(metadataDirty);
  const targetSkinState = useTargetSkinState(gameId, modId, ownerObjectId, targetSkin);

  useEffect(() => {
    let timer: number;
    if (metadataDirty) {
      setShowSavedStatus(false);
    } else if (!metadataDirty && prevDirty.current) {
      setShowSavedStatus(true);
      timer = window.setTimeout(() => setShowSavedStatus(false), 2000);
    }
    prevDirty.current = metadataDirty;
    return () => clearTimeout(timer);
  }, [metadataDirty]);

  useEffect(() => {
    if (!canEdit && isEditing) {
      onEditingChange(false);
    }
  }, [canEdit, isEditing, onEditingChange]);

  const savedBadge = showSavedStatus && (
    <span className="flex items-center gap-1 rounded border border-success/10 bg-success/5 px-1.5 py-0.5 text-xs font-normal normal-case tracking-normal text-success">
      <span className="w-1 h-1 rounded-full bg-success/50" />
      {t('preview:metadata.done_label')}
    </span>
  );

  const hasAuthor = Boolean(
    authorDraft && authorDraft.trim() && authorDraft.trim().toLowerCase() !== 'unknown',
  );
  const hasDescription = Boolean(descriptionDraft && descriptionDraft.trim());
  const hasAnyInfo = hasAuthor || hasDescription;

  if (!isEditing) {
    return (
      <section className="mb-3 space-y-2 rounded-lg border border-base-content/10 bg-base-200/25 px-3 py-2">
        {(hasAuthor || savedBadge) && (
          <div className="flex items-center justify-between gap-2 text-xs text-base-content/70">
            <div className="flex min-w-0 items-center gap-1.5">
              {hasAuthor && <span className="truncate font-medium">{authorDraft}</span>}
            </div>
            {savedBadge}
          </div>
        )}

        {!hideDescription && hasDescription && (
          <MetadataDescription
            modId={modId}
            activePath={activePath}
            descriptionDraft={descriptionDraft}
          />
        )}

        {!hideDescription && !hasDescription && gameId && activePath && (
          <MetadataReadmeFallback gameId={gameId} activePath={activePath} />
        )}

        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex min-w-0 items-center gap-2">
            {gameId && activePath && (
              <MetadataQuickMeta gameId={gameId} activePath={activePath} canEdit={canEdit} />
            )}
            {gameId && activePath && (
              <span className="h-3.5 w-px bg-base-content/15" aria-hidden="true" />
            )}
            <button
              type="button"
              className="btn btn-ghost btn-xs h-6 min-h-6 gap-1 px-2 text-xs font-medium text-base-content/75 hover:text-base-content"
              onClick={() => onEditingChange(true)}
              title={t('preview:metadata.edit_title')}
              disabled={!activePath || !canEdit}
            >
              {hasAnyInfo ? (
                <>
                  <Pencil size={11} aria-hidden="true" />
                  <span>{t('preview:actions.edit')}</span>
                </>
              ) : (
                <>
                  <Plus size={12} aria-hidden="true" />
                  <span>{t('preview:metadata.title')}</span>
                </>
              )}
            </button>
          </div>
        </div>
      </section>
    );
  }

  return (
    <div className="mb-4 flex flex-col rounded-lg border border-base-content/10 bg-base-200/25 p-3">
      <div className="mb-2 flex items-center justify-between">
        <h3 className="flex items-center gap-2 text-sm font-semibold text-base-content/80">
          {t('preview:metadata.title')}
          {metadataDirty && (
            <span className="rounded border border-primary/10 bg-primary/5 px-1.5 py-0.5 text-xs font-normal normal-case tracking-normal text-primary">
              {t('preview:metadata.auto_saving_label')}
            </span>
          )}
          {savedBadge}
        </h3>
        <div className="flex items-center gap-2">
          {metadataDirty ? (
            <button
              className="btn btn-ghost btn-xs text-warning"
              onClick={onDiscard}
              title={t('preview:metadata.revert_title')}
            >
              {t('preview:actions.revert')}
            </button>
          ) : (
            <button
              className="btn btn-ghost btn-xs text-primary"
              onClick={() => onEditingChange(false)}
            >
              {t('preview:actions.done')}
            </button>
          )}
        </div>
      </div>

      <div className="flex-1 overflow-y-auto">
        <div className="mb-2">
          <label className="label py-1" htmlFor="metadata-author-input">
            <span className="label-text text-xs">{t('preview:metadata.author')}</span>
          </label>
          <input
            id="metadata-author-input"
            aria-label={t('preview:metadata.author')}
            type="text"
            className="input input-bordered w-full bg-transparent text-sm"
            placeholder={t('preview:metadata.author_placeholder')}
            value={authorDraft}
            disabled={!activePath || !canEdit}
            onChange={(event) => onAuthorChange(event.target.value)}
          />
        </div>

        {!hideDescription && (
          <>
            <label className="label py-1" htmlFor="metadata-description-input">
              <span className="label-text text-xs">{t('preview:metadata.description')}</span>
            </label>
            <textarea
              id="metadata-description-input"
              aria-label={t('preview:metadata.description')}
              className="textarea textarea-bordered h-24 w-full resize-none bg-transparent text-sm"
              placeholder={t('preview:metadata.description_placeholder')}
              value={descriptionDraft}
              disabled={!activePath || !canEdit}
              onChange={(event) => onDescriptionChange(event.target.value)}
            />
          </>
        )}
        {gameId && activePath && (
          <div className="mt-2.5">
            <MetadataGameBananaLink
              gameId={gameId}
              activePath={activePath}
              canEdit={canEdit}
              alwaysShowInput
            />
          </div>
        )}
        <MetadataTargetSkinSelect
          inputId="metadata-target-skin-edit"
          gameId={gameId}
          modId={modId}
          targetSkinSource={targetSkinSource}
          canEdit={canEdit}
          state={targetSkinState}
        />
        {gameId && activePath && (
          <div className="mt-3 flex items-center justify-between gap-2 border-t border-base-content/10 pt-2.5">
            <MetadataQuickMeta gameId={gameId} activePath={activePath} canEdit={canEdit} />
          </div>
        )}
      </div>
    </div>
  );
}
