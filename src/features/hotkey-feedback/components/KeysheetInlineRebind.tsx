import { useEffect, useRef, useState } from 'react';
import { emit } from '@tauri-apps/api/event';
import { useQueryClient } from '@tanstack/react-query';
import { Check, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import type { ActiveKeyBinding } from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import { publishQueryInvalidations } from '@/shared/lib/queryRefresh';
import { toast } from '@/shared/ui/toast';

interface MatchedKeyLine {
  filename: string;
  sourceHash: string;
  lineIdx: number;
  updatedLine: string;
}

function findSingleKeyLine(
  entries: Awaited<ReturnType<typeof commands.readModIniDocuments>>,
  binding: ActiveKeyBinding,
  nextValue: string,
): { status: 'found'; match: MatchedKeyLine } | { status: 'missing' | 'ambiguous' } {
  const targetSection = binding.section_name.trim().toLowerCase();
  const targetKey = (binding.key ?? '').trim().toLowerCase();
  const matches: MatchedKeyLine[] = [];

  for (const entry of entries) {
    let currentSection = '';
    entry.document.raw_lines.forEach((rawLine, lineIdx) => {
      const trimmed = rawLine.trim();
      if (trimmed.startsWith('[') && trimmed.endsWith(']')) {
        currentSection = trimmed.slice(1, -1).trim().toLowerCase();
        return;
      }
      if (currentSection !== targetSection) return;
      const keyMatch = /^(\s*key\s*=\s*)(.+?)(\s*)$/i.exec(rawLine);
      if (!keyMatch) return;
      if (keyMatch[2]!.trim().toLowerCase() !== targetKey) return;
      matches.push({
        filename: entry.filename,
        sourceHash: entry.document.source_hash,
        lineIdx,
        updatedLine: `${keyMatch[1]!}${nextValue}${keyMatch[3]!}`,
      });
    });
  }

  if (matches.length === 0) return { status: 'missing' };
  if (matches.length > 1) return { status: 'ambiguous' };
  return { status: 'found', match: matches[0]! };
}

function isSafeBindingInput(value: string): boolean {
  if (!value || value.length > 64) return false;
  return !/[\r\n\0=[\]]/.test(value);
}

interface KeysheetInlineRebindProps {
  gameId: string;
  binding: ActiveKeyBinding;
  onClose: () => void;
}

export function KeysheetInlineRebind({ gameId, binding, onClose }: KeysheetInlineRebindProps) {
  const { t } = useTranslation(['layout', 'common']);
  const queryClient = useQueryClient();
  const [draft, setDraft] = useState(binding.key ?? '');
  const [saving, setSaving] = useState(false);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const handleSave = async () => {
    const nextValue = draft.trim();
    if (!isSafeBindingInput(nextValue) || saving) {
      if (!isSafeBindingInput(nextValue)) {
        toast.error(t('layout:keysheet.rebind_invalid'));
      }
      return;
    }
    if (nextValue.toLowerCase() === (binding.key ?? '').trim().toLowerCase()) {
      onClose();
      return;
    }

    setSaving(true);
    try {
      const docs = await commands.readModIniDocuments(gameId, binding.folder_path);
      if (!mountedRef.current) return;
      const result = findSingleKeyLine(docs, binding, nextValue);
      if (result.status !== 'found') {
        toast.error(
          t(
            result.status === 'ambiguous'
              ? 'layout:keysheet.rebind_ambiguous'
              : 'layout:keysheet.rebind_missing',
          ),
        );
        return;
      }
      await commands.writeModIni(
        gameId,
        binding.folder_path,
        result.match.filename,
        result.match.sourceHash,
        [{ line_idx: result.match.lineIdx, content: result.match.updatedLine }],
      );
      await publishQueryInvalidations(
        queryClient,
        [
          ['active-keybindings', gameId],
          ['keyviewerPreview', gameId],
          ['overlayKeybinds', gameId],
        ],
        'active',
      );
      void emit('overlay:keybinds_changed', { gameId }).catch(() => undefined);
      if (!mountedRef.current) return;
      toast.success(t('layout:keysheet.rebind_saved', { binding: nextValue }));
      onClose();
    } catch (error) {
      if (!mountedRef.current) return;
      toast.error(t('layout:keysheet.rebind_failed', { error: formatAppError(error) }));
    } finally {
      if (mountedRef.current) setSaving(false);
    }
  };

  return (
    <div className="flex items-center gap-1">
      <input
        type="text"
        autoFocus
        value={draft}
        disabled={saving}
        aria-label={t('layout:keysheet.rebind_input_label')}
        className="input input-xs input-bordered h-6 w-28 px-1.5 font-mono text-[11px]"
        onChange={(event) => setDraft(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === 'Enter') {
            event.preventDefault();
            event.stopPropagation();
            void handleSave();
          } else if (event.key === 'Escape') {
            event.preventDefault();
            event.stopPropagation();
            onClose();
          }
        }}
      />
      <button
        type="button"
        className="btn btn-primary btn-xs btn-square h-6 min-h-6 w-6"
        disabled={saving}
        aria-label={t('common:actions.save', 'Save')}
        onClick={() => void handleSave()}
      >
        <Check size={12} aria-hidden="true" />
      </button>
      <button
        type="button"
        className="btn btn-ghost btn-xs btn-square h-6 min-h-6 w-6"
        disabled={saving}
        aria-label={t('common:actions.cancel', 'Cancel')}
        onClick={onClose}
      >
        <X size={12} aria-hidden="true" />
      </button>
    </div>
  );
}
