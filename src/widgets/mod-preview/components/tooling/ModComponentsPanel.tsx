import { useQuery, useQueryClient } from '@tanstack/react-query';
import { emit } from '@tauri-apps/api/event';
import { Keyboard, Layers, Loader2 } from 'lucide-react';
import { type FormEvent, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { detailsKeys, modHealthKeys } from '@/entities/mod';
import { commands } from '@/shared/api/tauri/bindings';
import type { ModComponentEntry } from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import { publishQueryInvalidations, publishQueryScopes } from '@/shared/lib/queryRefresh';
import { useToastStore } from '@/shared/ui/toast';

interface ModComponentsPanelProps {
  gameId: string;
  folderPath: string;
}

function formatFriendlyPartName(relPath: string): string {
  const fileName = relPath.split('/').pop() ?? relPath;
  return fileName
    .replace(/^DISABLED[_\s-]*/i, '')
    .replace(/\.ini$/i, '')
    .replace(/[_-]+/g, ' ')
    .trim();
}

export function ModComponentsPanel({ gameId, folderPath }: ModComponentsPanelProps) {
  const { t } = useTranslation(['preview']);
  const queryClient = useQueryClient();
  const addToast = useToastStore((state) => state.addToast);
  const canAnalyze = typeof commands.analyzeModComponentsCmd === 'function';
  const canRekey = typeof commands.rekeyCycleVarCmd === 'function';

  const [varName, setVarName] = useState('');
  const [keyInput, setKeyInput] = useState('');
  const [submitting, setSubmitting] = useState(false);

  const analysisQuery = useQuery({
    queryKey: ['modComponents', gameId, folderPath],
    queryFn: () => commands.analyzeModComponentsCmd(gameId, folderPath),
    enabled: canAnalyze && !!gameId && !!folderPath,
    staleTime: 15_000,
  });

  const componentByPath = useMemo(() => {
    const map = new Map<string, ModComponentEntry>();
    for (const comp of analysisQuery.data?.components ?? []) {
      map.set(comp.rel_path, comp);
    }
    return map;
  }, [analysisQuery.data?.components]);

  const handleRekeySubmit = async (event: FormEvent) => {
    event.preventDefault();
    if (!canRekey || submitting) return;
    const trimmedVar = varName.trim();
    const trimmedKey = keyInput.trim();
    if (!trimmedVar || !trimmedKey) {
      addToast('error', 'Enter an option name and a new key.');
      return;
    }
    const normalizedVar = trimmedVar.startsWith('$') ? trimmedVar : `$${trimmedVar}`;

    setSubmitting(true);
    try {
      const result = await commands.rekeyCycleVarCmd(gameId, folderPath, normalizedVar, trimmedKey);
      if (result.skipped_already_set) {
        addToast('info', `Already set to ${result.new_key}.`);
      } else {
        addToast(
          'success',
          `Key updated: ${result.old_key ?? 'old'} → ${result.new_key}. Press F10 in game to reload.`,
        );
      }
      setKeyInput('');
      await Promise.all([
        publishQueryInvalidations(
          queryClient,
          [
            ['modComponents', gameId, folderPath],
            detailsKeys.iniDocuments(folderPath, gameId),
            modHealthKeys.report(gameId, folderPath),
            ['active-keybindings', gameId],
            ['keyviewerPreview', gameId],
            ['overlayKeybinds', gameId],
          ],
          'active',
        ),
        publishQueryScopes(queryClient, ['previewDetails'], 'active'),
      ]);
      void emit('overlay:keybinds_changed', { gameId }).catch(() => undefined);
    } catch (error) {
      addToast('error', formatAppError(error));
    } finally {
      setSubmitting(false);
    }
  };

  const groups = analysisQuery.data?.groups ?? [];
  const showGroups = canAnalyze && groups.length > 0;

  if (!showGroups && !canRekey) {
    return null;
  }

  return (
    <div className="mt-3 space-y-3 border-t border-base-content/10 pt-3 text-xs">
      {showGroups && (
        <div className="space-y-1.5">
          <div className="flex items-center gap-1.5 font-semibold text-base-content/80">
            <Layers size={13} className="text-base-content/60" aria-hidden="true" />
            <span>{t('components.part_options', 'Part options')}</span>
          </div>

          <ul className="space-y-1.5">
            {groups.map((group) => {
              const enabledCount = group.files.filter(
                (file) => componentByPath.get(file)?.enabled,
              ).length;
              const hasConflict = enabledCount > 1;
              return (
                <li
                  key={group.id}
                  className="rounded-md border border-base-content/10 bg-base-100/60 p-2"
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="truncate font-medium">{group.label}</span>
                    {hasConflict && (
                      <span className="badge badge-warning badge-xs shrink-0">
                        {t('components.active_count', { count: enabledCount })}
                      </span>
                    )}
                  </div>
                  <ul className="mt-1 space-y-0.5 text-[11px] text-base-content/75">
                    {group.files.map((file) => {
                      const comp = componentByPath.get(file);
                      const isActive = comp?.enabled ?? group.active_file === file;
                      return (
                        <li key={file} className="flex items-center justify-between gap-2">
                          <span className="truncate" title={file}>
                            {formatFriendlyPartName(file)}
                          </span>
                          <span
                            className={`shrink-0 rounded px-1.5 py-0.5 text-[10px] font-medium ${
                              isActive
                                ? 'bg-success/15 text-success'
                                : 'bg-base-content/10 text-base-content/50'
                            }`}
                          >
                            {isActive
                              ? t('components.state_active', 'Active')
                              : t('components.state_off', 'Off')}
                          </span>
                        </li>
                      );
                    })}
                  </ul>
                </li>
              );
            })}
          </ul>
        </div>
      )}

      {canRekey && (
        <form onSubmit={(event) => void handleRekeySubmit(event)} className="space-y-1.5">
          <div className="flex items-center gap-1.5 font-semibold text-base-content/80">
            <Keyboard size={13} className="text-base-content/60" aria-hidden="true" />
            <span>{t('components.change_hotkey', 'Change mod hotkey')}</span>
          </div>
          <div className="flex items-center gap-1.5">
            <input
              type="text"
              className="input input-bordered input-xs w-28"
              placeholder={t('components.option_placeholder', 'Option (e.g. swap)')}
              aria-label={t('components.option_aria', 'Option name')}
              value={varName}
              onChange={(event) => setVarName(event.target.value)}
              disabled={submitting}
            />
            <input
              type="text"
              className="input input-bordered input-xs min-w-0 flex-1"
              placeholder={t('components.key_placeholder', 'New key (e.g. Ctrl A, Mouse 4)')}
              aria-label={t('components.key_aria', 'New key')}
              value={keyInput}
              onChange={(event) => setKeyInput(event.target.value)}
              disabled={submitting}
            />
            <button
              type="submit"
              className="btn btn-primary btn-xs shrink-0"
              disabled={submitting || !varName.trim() || !keyInput.trim()}
            >
              {submitting ? (
                <Loader2 size={12} className="animate-spin" />
              ) : (
                t('components.apply', 'Apply')
              )}
            </button>
          </div>
          <p className="text-[11px] text-base-content/50">
            {t(
              'components.backup_hint',
              'Backup saved automatically. Press F10 in game to reload.',
            )}
          </p>
        </form>
      )}
    </div>
  );
}
