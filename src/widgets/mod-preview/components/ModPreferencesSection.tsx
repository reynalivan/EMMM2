import { useEffect, useMemo, useState } from 'react';
import { BookmarkCheck, Keyboard, Save, ShieldAlert, Sliders } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { SwapLockDialog } from '@/features/conflict-report';
import type {
  ModPreferenceKeySummaryDto,
  ModPreferenceUpdateEntry,
  ModPreferenceVarDto,
  ModPreferencesDto,
} from '@/shared/api/tauri/bindings';
import { formatBackHintText, formatKeyDisplay } from '@/shared/lib/formatKeyToken';
import ConfirmDialog from '../../../shared/ui/components/ui/ConfirmDialog';
import { PreferencesMoreMenu } from './PreferencesMoreMenu';
import { PreferenceVariableRow } from './PreferenceVariableRow';

type PendingConfirmAction = 'restore_orig' | 'reset_defaults' | null;

interface ModPreferencesSectionProps {
  gameId?: string | null;
  folderPath?: string | null;
  modName?: string | null;
  preferences: ModPreferencesDto | undefined;
  isLoading: boolean;
  isSaving: boolean;
  onSave: (entries: ModPreferenceUpdateEntry[]) => Promise<void> | void;
  onSaveAsDefault?: (entries: ModPreferenceUpdateEntry[]) => Promise<void> | void;
  onEnablePersist?: () => Promise<void> | void;
  onRestoreOriginal?: () => Promise<void> | void;
  onResetDefaults: () => Promise<void> | void;
  onPurgeOrphans?: () => Promise<void> | void;
}

const MAX_VISIBLE_VARS = 6;

const variableStorageKey = (v: ModPreferenceVarDto) => `${v.ini_rel_path ?? ''}::${v.var_name}`;

export default function ModPreferencesSection({
  gameId = null,
  folderPath = null,
  modName = null,
  preferences,
  isLoading,
  isSaving,
  onSave,
  onSaveAsDefault,
  onEnablePersist,
  onRestoreOriginal,
  onResetDefaults,
}: ModPreferencesSectionProps) {
  const { t } = useTranslation(['preview', 'common']);
  const [draftValues, setDraftValues] = useState<Record<string, string>>({});
  const [swapLockDialogOpen, setSwapLockDialogOpen] = useState(false);
  const [confirmAction, setConfirmAction] = useState<PendingConfirmAction>(null);
  const [showAllVars, setShowAllVars] = useState(false);

  useEffect(() => {
    setShowAllVars(false);
  }, [folderPath]);

  useEffect(() => {
    if (!preferences) {
      setDraftValues({});
      return;
    }
    const next: Record<string, string> = {};
    for (const variable of preferences.variables) {
      next[variableStorageKey(variable)] = variable.current_value;
    }
    setDraftValues(next);
  }, [preferences]);

  const duplicateVarNames = useMemo(() => {
    const counts = new Map<string, number>();
    for (const v of preferences?.variables ?? []) {
      const lower = v.var_name.toLowerCase();
      counts.set(lower, (counts.get(lower) ?? 0) + 1);
    }
    const dupes = new Set<string>();
    counts.forEach((count, name) => {
      if (count > 1) dupes.add(name);
    });
    return dupes;
  }, [preferences?.variables]);

  if (isLoading) {
    return null;
  }

  const variables: ModPreferenceVarDto[] = preferences?.variables ?? [];
  const keyCycles: ModPreferenceKeySummaryDto[] = preferences?.key_cycles ?? [];
  if (
    variables.length === 0 &&
    keyCycles.length === 0 &&
    !preferences?.has_user_ini &&
    !preferences?.has_orig_backup
  ) {
    return null;
  }

  const resolveUpdateKey = (v: ModPreferenceVarDto) => {
    if (v.raw_user_ini_key) return v.raw_user_ini_key;
    if (duplicateVarNames.has(v.var_name.toLowerCase()) && v.ini_rel_path) {
      return `${v.ini_rel_path}::${v.var_name}`;
    }
    return v.var_name;
  };

  const dirtyEntries: ModPreferenceUpdateEntry[] = variables.flatMap((v) => {
    const draft = (draftValues[variableStorageKey(v)] ?? v.current_value).trim();
    return draft !== v.current_value.trim() ? [{ key: resolveUpdateKey(v), value: draft }] : [];
  });
  const activeOrEditedEntries: ModPreferenceUpdateEntry[] = variables.flatMap((v) => {
    const draft = (draftValues[variableStorageKey(v)] ?? v.current_value).trim();
    return draft !== v.default_value.trim() || !v.is_persisted
      ? [{ key: resolveUpdateKey(v), value: draft }]
      : [];
  });
  const hasDirtyEdits = dirtyEntries.length > 0;
  const hasUserIniOverrides = variables.some((v) => v.is_dirty_in_user_ini);
  const unpersistedCount = preferences?.unpersisted_count ?? 0;
  const hasOrigBackup = preferences?.has_orig_backup ?? false;
  const anyPersistedDirty = dirtyEntries.some((entry) => {
    const match = variables.find((v) => resolveUpdateKey(v) === entry.key);
    return match?.is_persisted ?? true;
  });

  const visibleKeyCycles =
    variables.length > 0
      ? keyCycles.filter((cycle) => cycle.is_condition_met === false)
      : keyCycles;

  const executeConfirmedAction = async () => {
    const target = confirmAction;
    setConfirmAction(null);
    if (target === 'restore_orig') {
      await onRestoreOriginal?.();
    } else if (target === 'reset_defaults') {
      await onResetDefaults();
    }
  };

  return (
    <section className="mb-3 space-y-2 border-t border-base-content/8 pt-3">
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-1.5">
          <Sliders size={13} className="text-base-content/65" aria-hidden="true" />
          <h3
            className="text-xs font-semibold text-base-content/80"
            title={preferences?.has_user_ini ? t('preview:preferences.user_ini_badge') : undefined}
          >
            {t('preview:preferences.title')}
          </h3>
        </div>
        {(Boolean(gameId) ||
          hasUserIniOverrides ||
          (hasOrigBackup && Boolean(onRestoreOriginal))) && (
          <PreferencesMoreMenu
            gameId={gameId}
            hasUserIniOverrides={hasUserIniOverrides}
            hasOrigBackup={hasOrigBackup}
            isSaving={isSaving}
            onOpenSwapLock={() => setSwapLockDialogOpen(true)}
            onRequestRestoreOriginal={
              hasOrigBackup && onRestoreOriginal
                ? () => setConfirmAction('restore_orig')
                : undefined
            }
            onRequestResetDefaults={() => setConfirmAction('reset_defaults')}
          />
        )}
      </div>

      {unpersistedCount > 0 && onEnablePersist && (
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-warning/35 bg-warning/10 px-2.5 py-2 text-xs">
          <div className="flex items-center gap-1.5 text-warning">
            <ShieldAlert size={14} className="shrink-0 text-warning" aria-hidden="true" />
            <span>{t('preview:preferences.resets_banner', { count: unpersistedCount })}</span>
          </div>
          <button
            type="button"
            className="btn btn-warning btn-xs gap-1"
            disabled={isSaving}
            onClick={() => void onEnablePersist()}
            title={t('preview:preferences.remember_hint')}
          >
            <BookmarkCheck size={12} />
            {t('preview:preferences.remember_btn')}
          </button>
        </div>
      )}

      {variables.length > 0 && (
        <div className="space-y-2 rounded-lg border border-base-content/10 bg-base-200/40 p-2.5">
          {(showAllVars ? variables : variables.slice(0, MAX_VISIBLE_VARS)).map((variable) => {
            const storageKey = variableStorageKey(variable);
            return (
              <PreferenceVariableRow
                key={storageKey}
                variable={variable}
                value={draftValues[storageKey] ?? variable.current_value}
                disabled={isSaving || (!preferences?.has_user_ini && !onSaveAsDefault)}
                onChange={(nextValue) =>
                  setDraftValues((prev) => ({ ...prev, [storageKey]: nextValue }))
                }
              />
            );
          })}

          {variables.length > MAX_VISIBLE_VARS && (
            <button
              type="button"
              className="btn btn-ghost btn-xs w-full text-base-content/65 hover:text-base-content"
              onClick={() => setShowAllVars((prev) => !prev)}
            >
              {showAllVars ? 'Show less' : `+ View ${variables.length - MAX_VISIBLE_VARS} more`}
            </button>
          )}

          {((onSaveAsDefault && activeOrEditedEntries.length > 0) ||
            (hasDirtyEdits && preferences?.has_user_ini && anyPersistedDirty)) && (
            <div className="flex flex-wrap justify-end gap-1.5 pt-1">
              {onSaveAsDefault && activeOrEditedEntries.length > 0 ? (
                <button
                  type="button"
                  className="btn btn-primary btn-xs gap-1"
                  disabled={isSaving}
                  onClick={() => void onSaveAsDefault(activeOrEditedEntries)}
                  title={t('preview:preferences.save_default_hint')}
                >
                  <BookmarkCheck size={12} />
                  {hasDirtyEdits || !preferences?.has_user_ini
                    ? t('preview:preferences.save_default')
                    : t('preview:preferences.save_active_default')}
                </button>
              ) : (
                <button
                  type="button"
                  className="btn btn-primary btn-xs gap-1"
                  disabled={isSaving}
                  onClick={() => void onSave(dirtyEntries)}
                >
                  <Save size={12} />
                  {t('preview:actions.save')}
                </button>
              )}
            </div>
          )}
        </div>
      )}

      {visibleKeyCycles.length > 0 && (
        <div className="space-y-1.5 rounded-lg border border-base-content/10 bg-base-200/30 p-2.5 text-xs">
          <div className="flex items-center gap-1.5 text-[11px] font-medium text-base-content/70">
            <Keyboard size={12} aria-hidden="true" />
            <span>{t('preview:preferences.key_cycles_title')}</span>
          </div>
          {visibleKeyCycles.map((cycle) => {
            const conditionInactive = cycle.is_condition_met === false;
            return (
              <div
                key={cycle.section_name}
                className={`flex flex-wrap items-center justify-between gap-2 text-[11px] ${
                  conditionInactive ? 'opacity-45' : ''
                }`}
                title={conditionInactive ? t('preview:preferences.condition_inactive') : undefined}
              >
                <span className="truncate font-medium text-base-content/85">
                  {cycle.display_label}
                </span>
                <div className="flex items-center gap-1.5">
                  {conditionInactive && (
                    <span className="badge badge-ghost badge-xs">
                      {t('preview:preferences.condition_inactive')}
                    </span>
                  )}
                  {cycle.value_summary && (
                    <span className="font-mono text-base-content/55">{cycle.value_summary}</span>
                  )}
                  {cycle.key && (
                    <kbd className="kbd kbd-xs font-mono" title={cycle.key}>
                      {formatKeyDisplay(cycle.key) || cycle.key}
                    </kbd>
                  )}
                  {cycle.back &&
                    (() => {
                      const backHint = cycle.key
                        ? formatBackHintText(cycle.key, cycle.back)
                        : formatKeyDisplay(cycle.back);
                      return cycle.key ? (
                        <span
                          className="font-mono text-[10px] text-base-content/55"
                          title={cycle.back}
                        >
                          / {backHint}
                        </span>
                      ) : (
                        <kbd className="kbd kbd-xs font-mono" title={cycle.back}>
                          {backHint}
                        </kbd>
                      );
                    })()}
                </div>
              </div>
            );
          })}
        </div>
      )}

      {!preferences?.has_user_ini && (
        <p className="text-[11px] text-base-content/55">
          {t('preview:preferences.no_user_ini_hint')}
        </p>
      )}

      {gameId && (
        <SwapLockDialog
          open={swapLockDialogOpen}
          gameId={gameId}
          folderPath={folderPath}
          modName={modName}
          onClose={() => setSwapLockDialogOpen(false)}
        />
      )}

      <ConfirmDialog
        open={confirmAction !== null}
        title={
          confirmAction === 'restore_orig'
            ? t('preview:preferences.restore_orig_confirm_title')
            : t('preview:preferences.reset_defaults_confirm_title')
        }
        message={
          confirmAction === 'restore_orig'
            ? t('preview:preferences.restore_orig_confirm_msg')
            : t('preview:preferences.reset_defaults_confirm_msg')
        }
        confirmLabel={
          confirmAction === 'restore_orig'
            ? t('preview:preferences.restore_orig')
            : t('preview:preferences.reset_defaults')
        }
        danger={confirmAction === 'reset_defaults'}
        onCancel={() => setConfirmAction(null)}
        onConfirm={() => void executeConfirmedAction()}
      />
    </section>
  );
}
