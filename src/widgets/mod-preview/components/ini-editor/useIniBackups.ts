import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import {
  commands,
  type IniBackupDiff,
  type IniBackupEntry,
} from '../../../../shared/api/tauri/bindings';
import { formatAppError } from '../../../../shared/lib/appError';
import { toast } from '@/shared/ui/toast';

export interface ActiveIniBackupDiff {
  fileName: string;
  entry: IniBackupEntry;
  diff: IniBackupDiff;
}

export function useIniBackups(
  activeGameId: string | null,
  activePath: string | null,
  onBackupRestored?: () => void,
) {
  const { t } = useTranslation(['preview']);
  const [backupFile, setBackupFile] = useState<string | null>(null);
  const [backupEntries, setBackupEntries] = useState<IniBackupEntry[]>([]);
  const [isLoadingBackups, setIsLoadingBackups] = useState(false);
  const [restoringGen, setRestoringGen] = useState<number | null>(null);
  const [diffingGen, setDiffingGen] = useState<number | null>(null);
  const [activeDiff, setActiveDiff] = useState<ActiveIniBackupDiff | null>(null);
  const reqSeqRef = useRef(0);
  // Bumped only when the game or mod changes. Closing the backup panel bumps `reqSeqRef`, which
  // must not strand the busy flags or drop the result of a restore that already hit the disk.
  const contextEpochRef = useRef(0);

  useEffect(() => {
    reqSeqRef.current += 1;
    contextEpochRef.current += 1;
    setBackupFile(null);
    setBackupEntries([]);
    setIsLoadingBackups(false);
    setRestoringGen(null);
    setDiffingGen(null);
    setActiveDiff(null);
  }, [activeGameId, activePath]);

  const handleToggleBackups = async (fileName: string) => {
    if (backupFile === fileName) {
      reqSeqRef.current += 1;
      setBackupFile(null);
      setIsLoadingBackups(false);
      return;
    }
    if (!activeGameId || !activePath) return;
    const reqSeq = ++reqSeqRef.current;
    setBackupFile(fileName);
    setIsLoadingBackups(true);
    try {
      const entries = await commands.listIniBackups(activeGameId, activePath, fileName);
      if (reqSeq !== reqSeqRef.current) return;
      setBackupEntries(entries);
    } catch (error) {
      if (reqSeq !== reqSeqRef.current) return;
      setBackupEntries([]);
      toast.error(t('preview:ini_editor.backups_load_failed', { error: formatAppError(error) }));
    } finally {
      if (reqSeq === reqSeqRef.current) {
        setIsLoadingBackups(false);
      }
    }
  };

  const handleOpenDiff = async (fileName: string, entry: IniBackupEntry) => {
    if (!activeGameId || !activePath || diffingGen !== null) return;
    const reqSeq = reqSeqRef.current;
    const epoch = contextEpochRef.current;
    setDiffingGen(entry.generation);
    try {
      const diff = await commands.diffIniBackup(
        activeGameId,
        activePath,
        fileName,
        entry.generation,
      );
      if (epoch !== contextEpochRef.current || reqSeq !== reqSeqRef.current) return;
      setActiveDiff({ fileName, entry, diff });
    } catch (error) {
      if (epoch !== contextEpochRef.current) return;
      toast.error(t('preview:ini_editor.backup_diff_failed', { error: formatAppError(error) }));
    } finally {
      if (epoch === contextEpochRef.current) {
        setDiffingGen(null);
      }
    }
  };

  const handleRestoreBackup = async (
    fileName: string,
    entry: IniBackupEntry,
    expectedLiveHash: string | null = null,
  ) => {
    if (!activeGameId || !activePath || restoringGen !== null) return;
    const epoch = contextEpochRef.current;
    setRestoringGen(entry.generation);
    try {
      await commands.restoreIniBackup(
        activeGameId,
        activePath,
        fileName,
        entry.generation,
        expectedLiveHash,
      );
      if (epoch !== contextEpochRef.current) return;
      toast.success(t('preview:ini_editor.backup_restored', { name: entry.backup_name }));
      setBackupFile(null);
      setActiveDiff(null);
      onBackupRestored?.();
    } catch (error) {
      if (epoch !== contextEpochRef.current) return;
      toast.error(t('preview:ini_editor.backup_restore_failed', { error: formatAppError(error) }));
    } finally {
      if (epoch === contextEpochRef.current) {
        setRestoringGen(null);
      }
    }
  };

  return {
    backupFile,
    backupEntries,
    isLoadingBackups,
    restoringGen,
    diffingGen,
    activeDiff,
    setActiveDiff,
    handleToggleBackups,
    handleOpenDiff,
    handleRestoreBackup,
  };
}
