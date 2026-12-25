import { useCallback, useEffect, useRef, useState } from 'react';
import { commands } from '@/shared/api/tauri/bindings';
import type {
  ModPreferenceKeySummaryDto,
  ModPreferencesDto,
  ModPreferenceUpdateEntry,
} from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import { toast } from '@/shared/ui/toast';

function normalizeBindingText(raw: string): string {
  return raw.trim().toLowerCase().replace(/\s+/g, ' ');
}

export function formatKeyboardEventToMigoto(event: KeyboardEvent): string | null {
  const key = event.key;
  if (key === 'Control' || key === 'Shift' || key === 'Alt' || key === 'Meta') {
    return null;
  }
  const mods: string[] = [];
  if (event.ctrlKey) mods.push('ctrl');
  if (event.shiftKey) mods.push('shift');
  if (event.altKey) mods.push('alt');
  let mainKey = key.toLowerCase();
  if (mainKey === ' ') mainKey = 'space';
  else if (mainKey === 'arrowup') mainKey = 'up';
  else if (mainKey === 'arrowdown') mainKey = 'down';
  else if (mainKey === 'arrowleft') mainKey = 'left';
  else if (mainKey === 'arrowright') mainKey = 'right';
  else if (mainKey === 'escape') return null;
  else if ((mainKey === 'dead' || mainKey.length !== 1) && event.code) {
    // International keyboard fallback when Alt/Ctrl produces dead or non-ASCII chars.
    if (/^Key[A-Z]$/.test(event.code)) mainKey = event.code.slice(3).toLowerCase();
    else if (/^Digit[0-9]$/.test(event.code)) mainKey = event.code.slice(5);
  }
  if (!mainKey || mainKey.length > 16 || /[\r\n\0=[\]]/.test(mainKey)) {
    return null;
  }
  return [...mods, mainKey].join(' ');
}

function findSingleKeyLine(
  entries: Awaited<ReturnType<typeof commands.readModIniDocuments>>,
  sectionName: string,
  field: 'key' | 'back',
  oldKey: string | null,
  nextValue: string,
):
  | { filename: string; sourceHash: string; lineIdx: number; updatedLine: string }
  | 'missing'
  | 'ambiguous' {
  const targetSection = sectionName.trim().toLowerCase();
  const targetKey = (oldKey ?? '').trim().toLowerCase();
  const lineRe =
    field === 'back' ? /^(\s*back\s*=\s*)(.+?)(\s*)$/i : /^(\s*key\s*=\s*)(.+?)(\s*)$/i;
  const fallbackPrefix = field === 'back' ? 'back = ' : 'key = ';
  const matches: { filename: string; sourceHash: string; lineIdx: number; updatedLine: string }[] =
    [];

  for (const entry of entries) {
    let currentSection = '';
    entry.document.raw_lines.forEach((rawLine, lineIdx) => {
      const trimmed = rawLine.trim();
      if (trimmed.startsWith('[') && trimmed.endsWith(']')) {
        currentSection = trimmed.slice(1, -1).trim().toLowerCase();
        return;
      }
      if (currentSection !== targetSection) return;
      const keyMatch = lineRe.exec(rawLine);
      if (!keyMatch) return;
      const existing = (keyMatch[2] ?? '').trim().toLowerCase();
      if (targetKey && existing !== targetKey) return;
      matches.push({
        filename: entry.filename,
        sourceHash: entry.document.source_hash,
        lineIdx,
        updatedLine: `${keyMatch[1] ?? fallbackPrefix}${nextValue}${keyMatch[3] ?? ''}`,
      });
    });
  }

  if (matches.length === 0) return 'missing';
  if (matches.length > 1) return 'ambiguous';
  return matches[0]!;
}

interface UsePartsKeysOptions {
  open: boolean;
  active: boolean;
  gameId: string;
  folderPath: string;
  onMutated?: () => void;
  t: (key: string, params?: Record<string, unknown>) => string;
}

export function usePartsKeysController({
  open,
  active,
  gameId,
  folderPath,
  onMutated,
  t,
}: UsePartsKeysOptions) {
  const [prefs, setPrefs] = useState<ModPreferencesDto | null>(null);
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [recordingTarget, setRecordingTarget] = useState<{
    section: string;
    field: 'key' | 'back';
  } | null>(null);
  const reqIdRef = useRef(0);
  const loadedOnceRef = useRef(false);

  const loadPrefs = useCallback(async () => {
    if (typeof commands.getModPreferences !== 'function') return;
    const reqId = ++reqIdRef.current;
    setLoading(true);
    try {
      const next = await commands.getModPreferences(gameId, folderPath);
      if (reqId !== reqIdRef.current) return;
      setPrefs(next);
      setDrafts({});
    } catch (err) {
      if (reqId === reqIdRef.current) {
        toast.error(formatAppError(err));
      }
    } finally {
      if (reqId === reqIdRef.current) {
        setLoading(false);
      }
    }
  }, [folderPath, gameId]);

  useEffect(() => {
    if (!open) {
      loadedOnceRef.current = false;
      setRecordingTarget(null);
      setDrafts({});
      return;
    }
    if (!active || loadedOnceRef.current) return;
    loadedOnceRef.current = true;
    void loadPrefs();
  }, [active, loadPrefs, open]);

  const setVarDraft = (varName: string, value: string, baseline: string) => {
    setDrafts((prev) => {
      const next = { ...prev };
      if (value === baseline) {
        delete next[varName];
      } else {
        next[varName] = value;
      }
      return next;
    });
  };

  const dirtyCount = Object.keys(drafts).length;

  const handleSaveDefaults = async () => {
    if (!prefs || dirtyCount === 0) return;
    const entries: ModPreferenceUpdateEntry[] = Object.entries(drafts).map(([key, value]) => ({
      key,
      value,
    }));
    setBusy(true);
    try {
      const count = await commands.saveModPreferencesToIniCmd(gameId, folderPath, entries);
      toast.success(t('glossy_skin.parts_saved_toast', { count }));
      onMutated?.();
      await loadPrefs();
    } catch (err) {
      toast.error(formatAppError(err));
    } finally {
      setBusy(false);
    }
  };

  const handleEnablePersist = async () => {
    setBusy(true);
    try {
      const report = await commands.enableModIniPersistCmd(gameId, folderPath);
      toast.success(t('glossy_skin.parts_persist_enabled', { count: report.updated_vars }));
      onMutated?.();
      await loadPrefs();
    } catch (err) {
      toast.error(formatAppError(err));
    } finally {
      setBusy(false);
    }
  };

  const handleRestoreOrig = async () => {
    setBusy(true);
    try {
      const count = await commands.restoreModIniOrigBackupsCmd(gameId, folderPath);
      toast.success(t('glossy_skin.parts_restored_toast', { count }));
      onMutated?.();
      await loadPrefs();
    } catch (err) {
      toast.error(formatAppError(err));
    } finally {
      setBusy(false);
    }
  };

  const handleRebindKey = useCallback(
    async (
      cycle: ModPreferenceKeySummaryDto,
      rawNextKey: string,
      field: 'key' | 'back' = 'key',
    ) => {
      const nextKey = rawNextKey.trim();
      if (!nextKey || /[\r\n\0=[\]]/.test(nextKey)) {
        toast.error(t('glossy_skin.parts_key_invalid'));
        return;
      }
      const currentVal = field === 'back' ? cycle.back : cycle.key;
      const normNext = normalizeBindingText(nextKey);
      if (normNext === normalizeBindingText(currentVal ?? '')) {
        setRecordingTarget(null);
        return;
      }
      const conflict = prefs?.key_cycles.find((other) => {
        const sameSection = other.section_name === cycle.section_name;
        const matchesPrimary =
          !(sameSection && field === 'key') &&
          other.key &&
          normalizeBindingText(other.key) === normNext;
        const matchesBack =
          !(sameSection && field === 'back') &&
          other.back &&
          normalizeBindingText(other.back) === normNext;
        return matchesPrimary || matchesBack;
      });
      if (conflict) {
        toast.error(
          t('glossy_skin.parts_key_conflict', {
            key: nextKey,
            other: conflict.display_label,
          }),
        );
        return;
      }
      setBusy(true);
      try {
        const docs = await commands.readModIniDocuments(gameId, folderPath);
        const found = findSingleKeyLine(docs, cycle.section_name, field, currentVal, nextKey);
        if (found === 'missing' || found === 'ambiguous') {
          toast.error(t('glossy_skin.parts_key_update_failed'));
          return;
        }
        await commands.writeModIni(gameId, folderPath, found.filename, found.sourceHash, [
          { line_idx: found.lineIdx, content: found.updatedLine },
        ]);
        toast.success(
          t('glossy_skin.parts_key_saved', { label: cycle.display_label, key: nextKey }),
        );
        setRecordingTarget(null);
        onMutated?.();
        await loadPrefs();
      } catch (err) {
        toast.error(formatAppError(err));
      } finally {
        setBusy(false);
      }
    },
    [folderPath, gameId, loadPrefs, onMutated, prefs?.key_cycles, t],
  );

  // Global keyboard listener while capturing a new shortcut inside the Key Recorder.
  useEffect(() => {
    if (!open || !recordingTarget || !prefs) return;
    const cycle = prefs.key_cycles.find((c) => c.section_name === recordingTarget.section);
    if (!cycle) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        event.stopPropagation();
        setRecordingTarget(null);
        return;
      }
      const formatted = formatKeyboardEventToMigoto(event);
      if (!formatted) return;
      event.preventDefault();
      event.stopPropagation();
      void handleRebindKey(cycle, formatted, recordingTarget.field);
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [handleRebindKey, open, prefs, recordingTarget]);

  const handleApplyKeybindGuard = useCallback(
    async (options?: {
      slotGuardExpr?: string | null;
      injectObjectDetected?: boolean;
      scopeKeybinds?: boolean;
    }) => {
      if (typeof commands.applyKeybindScopeCmd !== 'function') return;
      setBusy(true);
      try {
        const res = await commands.applyKeybindScopeCmd(gameId, folderPath, {
          slot_guard_expr: options?.slotGuardExpr?.trim() || null,
          inject_object_detected: options?.injectObjectDetected ?? true,
          scope_keybinds: options?.scopeKeybinds ?? true,
        });
        if (res.changed_files.length === 0) {
          toast.info(
            t('glossy_skin.parts_guard_already_set', {
              defaultValue: 'Shortcuts are already protected.',
            }),
          );
        } else {
          toast.success(
            t('glossy_skin.parts_guard_applied', {
              files: res.changed_files.length,
              keys: res.scoped_key_sections,
              defaultValue: `Protected ${res.scoped_key_sections} shortcut(s) across ${res.changed_files.length} file(s).`,
            }),
          );
          onMutated?.();
          await loadPrefs();
        }
      } catch (err) {
        toast.error(formatAppError(err));
      } finally {
        setBusy(false);
      }
    },
    [folderPath, gameId, loadPrefs, onMutated, t],
  );

  return {
    prefs,
    loading,
    busy,
    drafts,
    dirtyCount,
    recordingTarget,
    setRecordingTarget,
    setVarDraft,
    reloadPrefs: loadPrefs,
    handleSaveDefaults,
    handleEnablePersist,
    handleRestoreOrig,
    handleRebindKey,
    handleApplyKeybindGuard,
  };
}
