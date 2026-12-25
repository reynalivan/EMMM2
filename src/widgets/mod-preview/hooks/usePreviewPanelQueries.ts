import { useMemo } from 'react';
import { useQuery } from '@tanstack/react-query';
import { useModUpdates } from '@/entities/mod';
import { commands } from '@/shared/api/tauri/bindings';
import { formatControlSectionLabel, normalizeKeySignature } from '@/shared/lib/keybindingDisplay';

interface UsePreviewPanelQueriesOptions {
  activeGameId: string | null;
  interactiveActivePath: string | null;
  selectedFolderName?: string | null;
  selectedFolderOwnerObjectId?: string | null;
  hasKeyBindSections: boolean;
  safeModeActive: boolean;
}

export function usePreviewPanelQueries({
  activeGameId,
  interactiveActivePath,
  selectedFolderName,
  selectedFolderOwnerObjectId,
  hasKeyBindSections,
  safeModeActive,
}: UsePreviewPanelQueriesOptions) {
  const modUpdatesQuery = useModUpdates(activeGameId);
  const availableUpdateCount = useMemo(() => {
    if (!interactiveActivePath || !Array.isArray(modUpdatesQuery.data)) return 0;
    const norm = interactiveActivePath.replace(/\\/g, '/').toLowerCase();
    const match = modUpdatesQuery.data.find(
      (item) => item.folder_path.replace(/\\/g, '/').toLowerCase() === norm,
    );
    if (!match || match.status !== 'available') return 0;
    if (safeModeActive && !match.is_safe) return 0;
    return match.diff.added.length + match.diff.changed.length > 0 ? 1 : 0;
  }, [interactiveActivePath, modUpdatesQuery.data, safeModeActive]);

  const activeKeybindingsQuery = useQuery({
    queryKey: ['active-keybindings', activeGameId],
    queryFn: () => commands.getActiveKeybindings(activeGameId!),
    enabled: Boolean(
      activeGameId &&
      interactiveActivePath &&
      hasKeyBindSections &&
      typeof commands.getActiveKeybindings === 'function',
    ),
    staleTime: 15_000,
  });

  const crossModConflicts = useMemo(() => {
    const map = new Map<string, string[]>();
    const rows = activeKeybindingsQuery.data;
    if (!rows || !interactiveActivePath) return map;
    const currentFolderNorm = interactiveActivePath.replace(/\\/g, '/').toLowerCase();
    const currentObjectName = selectedFolderOwnerObjectId ? selectedFolderName : null;

    for (const row of rows) {
      if (row.folder_path.replace(/\\/g, '/').toLowerCase() === currentFolderNorm) continue;
      if (
        currentObjectName &&
        row.matched_alias_name &&
        row.matched_alias_name.trim().toLowerCase() !== currentObjectName.trim().toLowerCase()
      ) {
        continue;
      }
      const ownerLabel = `${row.mod_name} · ${formatControlSectionLabel(row.section_name)}`;
      for (const raw of [row.key, row.back]) {
        const signature = normalizeKeySignature(raw);
        if (!signature) continue;
        const list = map.get(signature) ?? [];
        if (!list.includes(ownerLabel)) {
          list.push(ownerLabel);
        }
        map.set(signature, list);
      }
    }
    return map;
  }, [
    activeKeybindingsQuery.data,
    interactiveActivePath,
    selectedFolderName,
    selectedFolderOwnerObjectId,
  ]);

  return {
    availableUpdateCount,
    crossModConflicts,
  };
}
