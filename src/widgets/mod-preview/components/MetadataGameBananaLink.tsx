import { useEffect, useState } from 'react';
import { ExternalLink, Link2, Unlink } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useQueryClient } from '@tanstack/react-query';
import { useAppStore } from '@/app/store';
import { commands, type ModGbLinkDto } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { parseGameBananaModUrl } from '@/shared/lib/gamebananaUrl';
import { publishQueryInvalidations } from '@/shared/lib/queryRefresh';
import { toast } from '@/shared/ui/toast';

interface MetadataGameBananaLinkProps {
  gameId: string;
  activePath: string;
  canEdit: boolean;
  alwaysShowInput?: boolean;
}

export function MetadataGameBananaLink({
  gameId,
  activePath,
  canEdit,
  alwaysShowInput = false,
}: MetadataGameBananaLinkProps) {
  const { t } = useTranslation(['preview']);
  const queryClient = useQueryClient();
  const [gbLink, setGbLink] = useState<ModGbLinkDto | null>(null);
  const [gbInputOpen, setGbInputOpen] = useState(false);
  const [gbUrlInput, setGbUrlInput] = useState('');
  const [isMutatingLink, setIsMutatingLink] = useState(false);

  useEffect(() => {
    if (typeof commands.discoverGetModLink !== 'function') {
      setGbLink(null);
      return;
    }
    let active = true;
    setGbInputOpen(false);
    setGbUrlInput('');
    void commands
      .discoverGetModLink(gameId, null, activePath)
      .then((link) => {
        if (active) setGbLink(link ?? null);
      })
      .catch(() => {
        if (active) setGbLink(null);
      });
    return () => {
      active = false;
    };
  }, [gameId, activePath]);

  const invalidateGbQueries = () => {
    void publishQueryInvalidations(
      queryClient,
      [
        ['mod-updates', gameId],
        ['discover-known-ids', gameId],
        ['discover-mod-link', gameId],
      ],
      'active',
    );
  };

  const handleLinkGameBanana = async () => {
    const parsedId = parseGameBananaModUrl(gbUrlInput);
    if (!parsedId) {
      toast.warning(
        t('preview:metadata.gb_invalid_url', 'Enter a valid GameBanana mod URL or numeric ID'),
      );
      return;
    }
    setIsMutatingLink(true);
    try {
      const linked = await commands.discoverLinkLocalMod(
        gameId,
        null,
        activePath,
        gbUrlInput.trim(),
        null,
      );
      setGbLink(linked);
      setGbInputOpen(false);
      setGbUrlInput('');
      invalidateGbQueries();
      toast.success(
        t('preview:metadata.gb_linked_toast', {
          id: linked.gb_item_id ?? parsedId,
          defaultValue: `Linked to GameBanana #${linked.gb_item_id ?? parsedId}`,
        }),
      );
    } catch (error) {
      toast.error(formatAppError(error));
    } finally {
      setIsMutatingLink(false);
    }
  };

  const handleUnlinkGameBanana = async () => {
    setIsMutatingLink(true);
    try {
      await commands.discoverUnlinkLocalMod(gameId, null, activePath);
      setGbLink(null);
      invalidateGbQueries();
      toast.info(t('preview:metadata.gb_unlinked_toast', 'Removed GameBanana link'));
    } catch (error) {
      toast.error(formatAppError(error));
    } finally {
      setIsMutatingLink(false);
    }
  };

  const handleOpenExternal = (url: string) => {
    void commands.browserOpenExternally(url).catch((error) => {
      toast.error(formatAppError(error));
    });
  };

  return (
    <div className="flex flex-wrap items-center gap-2 text-xs">
      {gbLink?.gb_item_id ? (
        <>
          <span className="badge badge-info badge-outline badge-xs gap-1 font-mono">
            <Link2 size={10} aria-hidden="true" />
            {t('preview:metadata.gb_id_badge', { id: gbLink.gb_item_id })}
          </span>
          <button
            type="button"
            className="btn btn-ghost btn-xs"
            onClick={() =>
              useAppStore
                .getState()
                .openDiscoverModTarget(gbLink.gb_item_id!, gbLink.gb_file_id ?? null, null)
            }
          >
            {t('preview:metadata.gb_view_discover', 'View in Discover')}
          </button>
          {gbLink.profile_url && (
            <button
              type="button"
              className="btn btn-ghost btn-xs gap-1"
              onClick={() => handleOpenExternal(gbLink.profile_url!)}
            >
              <ExternalLink size={11} aria-hidden="true" />
            </button>
          )}
          {canEdit && (
            <button
              type="button"
              className="btn btn-ghost btn-xs ml-auto gap-1 text-error"
              disabled={isMutatingLink}
              onClick={() => void handleUnlinkGameBanana()}
            >
              <Unlink size={11} aria-hidden="true" />
              {t('preview:metadata.gb_unlink', 'Unlink')}
            </button>
          )}
        </>
      ) : canEdit ? (
        alwaysShowInput || gbInputOpen ? (
          <div className="w-full space-y-1">
            <label className="label py-0" htmlFor="metadata-gamebanana-input">
              <span className="label-text flex items-center gap-1 text-xs">
                <Link2 size={11} aria-hidden="true" />
                {t('preview:metadata.gb_link_label', 'GameBanana link')}
              </span>
            </label>
            <div className="flex w-full items-center gap-1.5">
              <input
                id="metadata-gamebanana-input"
                type="text"
                className="input input-bordered input-xs flex-1 bg-transparent font-mono"
                placeholder={t(
                  'preview:metadata.gb_input_placeholder',
                  'https://gamebanana.com/mods/12345 or ID',
                )}
                value={gbUrlInput}
                disabled={isMutatingLink}
                onChange={(e) => setGbUrlInput(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') void handleLinkGameBanana();
                }}
              />
              <button
                type="button"
                className="btn btn-primary btn-xs"
                disabled={isMutatingLink || !gbUrlInput.trim()}
                onClick={() => void handleLinkGameBanana()}
              >
                {t('preview:metadata.gb_link_save', 'Link')}
              </button>
              {!alwaysShowInput && (
                <button
                  type="button"
                  className="btn btn-ghost btn-xs"
                  onClick={() => setGbInputOpen(false)}
                >
                  {t('common:action.cancel', 'Cancel')}
                </button>
              )}
            </div>
          </div>
        ) : (
          <button
            type="button"
            className="btn btn-ghost btn-xs gap-1 text-base-content/65 hover:text-base-content"
            onClick={() => setGbInputOpen(true)}
          >
            <Link2 size={12} aria-hidden="true" />
            {t('preview:metadata.gb_link_btn', 'Link to GameBanana...')}
          </button>
        )
      ) : null}
    </div>
  );
}
