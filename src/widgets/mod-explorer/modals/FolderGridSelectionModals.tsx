import { ExportPackModal } from '@/features/modpack-export';
import { ModMergerModal } from '@/features/mod-merger';
import { BatchCropQueueModal } from '@/features/thumbnail-crop';
import type { useBatchCropSelection } from '../hooks/useBatchCropSelection';

interface FolderGridSelectionModalsProps {
  activeGameId: string | null;
  selectedPaths: string[];
  currentPath: string[];
  exportPackOpen: boolean;
  onCloseExportPack: () => void;
  mergeModsOpen: boolean;
  onCloseMergeMods: () => void;
  batchCrop: ReturnType<typeof useBatchCropSelection>;
}

export function FolderGridSelectionModals({
  activeGameId,
  selectedPaths,
  currentPath,
  exportPackOpen,
  onCloseExportPack,
  mergeModsOpen,
  onCloseMergeMods,
  batchCrop,
}: FolderGridSelectionModalsProps) {
  if (!activeGameId) return null;

  const currentFolderName = currentPath.length > 0 ? currentPath[currentPath.length - 1] : null;

  return (
    <>
      {exportPackOpen && (
        <ExportPackModal
          open
          gameId={activeGameId}
          modPaths={selectedPaths}
          defaultPackName={currentFolderName ?? 'modpack'}
          onClose={onCloseExportPack}
        />
      )}

      {mergeModsOpen && (
        <ModMergerModal
          open
          gameId={activeGameId}
          initialSources={selectedPaths}
          defaultOutputName={currentFolderName ? `${currentFolderName}_Merged` : 'MergedPack'}
          onClose={onCloseMergeMods}
        />
      )}

      {batchCrop.open && (
        <BatchCropQueueModal
          open
          allowDelete={false}
          items={batchCrop.items}
          onClose={batchCrop.close}
          onApply={batchCrop.apply}
        />
      )}
    </>
  );
}
