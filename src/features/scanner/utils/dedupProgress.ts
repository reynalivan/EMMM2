import type { DupScanEvent } from '@/entities/workspace';

export type DedupScanStage = 'walk' | 'hash' | 'group';

export interface DedupScanProgress {
  isScanning: boolean;
  totalFolders: number;
  scannedFolders: number;
  currentFolder: string;
  error: string;
}

export const IDLE_DEDUP_SCAN_PROGRESS: DedupScanProgress = {
  isScanning: false,
  totalFolders: 0,
  scannedFolders: 0,
  currentFolder: '',
  error: '',
};

const STAGE_PREFIX_RE = /^\[(walk|hash|group)\]\s*(.*)$/;

export function parseDedupStage(rawFolder: string): {
  stage: DedupScanStage | null;
  label: string;
} {
  const match = STAGE_PREFIX_RE.exec(rawFolder);
  if (!match) {
    return { stage: null, label: rawFolder };
  }
  return {
    stage: match[1] as DedupScanStage,
    label: match[2] ?? '',
  };
}

export function reduceDedupProgress(
  current: DedupScanProgress,
  event: DupScanEvent,
): DedupScanProgress {
  switch (event.event) {
    case 'started':
      return {
        ...current,
        isScanning: true,
        totalFolders: event.data.totalFolders,
        scannedFolders: 0,
        currentFolder: '',
        error: '',
      };
    case 'progress':
      return {
        ...current,
        totalFolders: event.data.totalFolders,
        scannedFolders: event.data.processedFolders,
        currentFolder: event.data.currentFolder,
      };
    case 'finished':
    case 'cancelled':
      return { ...current, isScanning: false };
    case 'failed':
      return { ...current, isScanning: false, error: event.data.message };
    case 'match':
      return current;
  }
}
