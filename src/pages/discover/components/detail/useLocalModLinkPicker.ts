import { useEffect, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { commands, type WorkspaceExplorerNode } from '@/shared/api/tauri/bindings';
import { publishQueryInvalidations } from '@/shared/lib/queryRefresh';
import { toast } from '@/shared/ui/toast';
import { discoverKeys } from '../../hooks/useDiscoverData';
import { formatDiscoverError } from '../../utils/formatDiscoverError';

interface UseLocalModLinkPickerOptions {
  gameId: string;
  modId: number;
  highlightFileId: number | null;
  firstFileId: number | null;
  safeModeActive: boolean;
}

export function useLocalModLinkPicker({
  gameId,
  modId,
  highlightFileId,
  firstFileId,
  safeModeActive,
}: UseLocalModLinkPickerOptions) {
  const { t } = useTranslation('discover');
  const queryClient = useQueryClient();

  const [linkPickerOpen, setLinkPickerOpen] = useState(false);
  const [linkObjectPath, setLinkObjectPath] = useState('');
  const [linkDrillPath, setLinkDrillPath] = useState('');
  const [linkSearch, setLinkSearch] = useState('');
  const [localMods, setLocalMods] = useState<WorkspaceExplorerNode[]>([]);
  const [localModsCursor, setLocalModsCursor] = useState<string | null>(null);
  const [loadingLocalMods, setLoadingLocalMods] = useState(false);
  const [loadingMoreLocalMods, setLoadingMoreLocalMods] = useState(false);
  const [linkingModPath, setLinkingModPath] = useState<string | null>(null);
  const pageRequestSeqRef = useRef(0);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      pageRequestSeqRef.current += 1;
    };
  }, []);

  const effectiveLinkSubPath = linkDrillPath || linkObjectPath;

  const buildPageInput = (cursor: string | null) => ({
    query: {
      game_id: gameId,
      explorer_sub_path: effectiveLinkSubPath || null,
      search_query: linkSearch.trim() || null,
      sort_field: 'name' as const,
      sort_order: 'asc' as const,
      safety_filter: safeModeActive ? ('safe' as const) : ('all' as const),
    },
    cursor,
    page_size: 200,
  });

  useEffect(() => {
    setLinkPickerOpen(false);
    setLinkDrillPath('');
    setLocalModsCursor(null);
  }, [modId]);

  useEffect(() => {
    if (!linkPickerOpen || typeof commands.getWorkspaceExplorerPage !== 'function') return;
    let active = true;
    const requestSeq = ++pageRequestSeqRef.current;
    setLoadingLocalMods(true);
    setLocalModsCursor(null);
    void commands
      .getWorkspaceExplorerPage(buildPageInput(null))
      .then((page) => {
        if (!active || pageRequestSeqRef.current !== requestSeq) return;
        const rows = (page?.items ?? []).filter(
          (node) => node.node_kind === 'terminal_mod' || node.node_kind === 'container',
        );
        setLocalMods(rows);
        setLocalModsCursor(page?.next_cursor ?? null);
      })
      .catch(() => {
        if (active && pageRequestSeqRef.current === requestSeq) {
          setLocalMods([]);
          setLocalModsCursor(null);
        }
      })
      .finally(() => {
        if (active && pageRequestSeqRef.current === requestSeq) setLoadingLocalMods(false);
      });
    return () => {
      active = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [linkPickerOpen, gameId, effectiveLinkSubPath, linkSearch, safeModeActive]);

  const handleLoadMoreLocalMods = async () => {
    if (
      !localModsCursor ||
      loadingMoreLocalMods ||
      typeof commands.getWorkspaceExplorerPage !== 'function'
    ) {
      return;
    }
    const requestSeq = ++pageRequestSeqRef.current;
    setLoadingMoreLocalMods(true);
    try {
      const page = await commands.getWorkspaceExplorerPage(buildPageInput(localModsCursor));
      if (!mountedRef.current || pageRequestSeqRef.current !== requestSeq) return;
      const rows = (page?.items ?? []).filter(
        (node) => node.node_kind === 'terminal_mod' || node.node_kind === 'container',
      );
      setLocalMods((prev) => {
        const seen = new Set(prev.map((item) => item.path));
        return [...prev, ...rows.filter((item) => !seen.has(item.path))];
      });
      setLocalModsCursor(page?.next_cursor ?? null);
    } catch (err) {
      if (mountedRef.current && pageRequestSeqRef.current === requestSeq) {
        toast.error(formatDiscoverError(err, t));
      }
    } finally {
      if (mountedRef.current && pageRequestSeqRef.current === requestSeq) {
        setLoadingMoreLocalMods(false);
      }
    }
  };

  const handleOpenLinkContainer = (node: WorkspaceExplorerNode) => {
    const nextPath = effectiveLinkSubPath
      ? `${effectiveLinkSubPath}/${node.folder_name}`
      : node.folder_name;
    setLinkDrillPath(nextPath);
  };

  const handleNavigateLinkUp = () => {
    if (!linkDrillPath) return;
    const lastSlash = linkDrillPath.lastIndexOf('/');
    const parentPath = lastSlash > 0 ? linkDrillPath.slice(0, lastSlash) : '';
    setLinkDrillPath(parentPath === linkObjectPath ? '' : parentPath);
  };

  const handleLinkToLocalMod = async (node: WorkspaceExplorerNode) => {
    setLinkingModPath(node.path);
    try {
      const targetFileId = highlightFileId ?? firstFileId ?? null;
      await commands.discoverLinkLocalMod(gameId, node.id, node.path, String(modId), targetFileId);
      void publishQueryInvalidations(
        queryClient,
        [['mod-updates', gameId], discoverKeys.knownIds(gameId)],
        'active',
      );
      setLinkPickerOpen(false);
      toast.success(
        t('detail.linked_local_toast', {
          name: node.display_name || node.name,
          defaultValue: `Linked local mod "${node.display_name || node.name}"`,
        }),
      );
    } catch (err) {
      toast.error(formatDiscoverError(err, t));
    } finally {
      setLinkingModPath(null);
    }
  };

  return {
    linkPickerOpen,
    setLinkPickerOpen,
    linkObjectPath,
    setLinkObjectPath,
    linkDrillPath,
    setLinkDrillPath,
    linkSearch,
    setLinkSearch,
    localMods,
    localModsCursor,
    loadingLocalMods,
    loadingMoreLocalMods,
    linkingModPath,
    handleLoadMoreLocalMods,
    handleOpenLinkContainer,
    handleNavigateLinkUp,
    handleLinkToLocalMod,
  };
}
