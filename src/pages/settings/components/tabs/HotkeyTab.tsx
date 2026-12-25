import { formatAppError } from '../../../../shared/lib/appError';
import { publishQueryInvalidations } from '../../../../shared/lib/queryRefresh';
import { useEffect, useRef, useState } from 'react';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { AlertTriangle } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { AdvancedKeybindModal } from '@/widgets/mod-preview';
import type { HotkeyConfig, KeyViewerConfig } from '@/entities/settings';
import { useSettings } from '@/entities/settings';
import { commands } from '@/shared/api/tauri/bindings';
import { useToastStore } from '@/shared/ui/toast';
import {
  detectConflicts,
  detectKeyviewerPageConflicts,
  detectPresetShortcutConflicts,
  type ReservedBinding,
} from '../../utils/hotkeyConflicts';
import { SettingsRow, SettingsSection } from '../SettingsLayout';
import {
  DEFAULT_HOTKEYS,
  DEFAULT_KEYVIEWER,
  normalizeHotkeys,
  type CaptureKeyTarget,
  type ResolvedHotkeyConfig,
} from './hotkeyConfigDefaults';
import { KeyBindingRow } from './KeyBindingRow';
import { KeyViewerSettingsSection } from './KeyViewerSettingsSection';
import { OverlayGamepadSection } from './OverlayGamepadSection';

interface HotkeyDraftSnapshot {
  revision: number | undefined;
  hotkeysJson: string;
  keyviewerJson: string;
}

function buildSnapshot(settings: {
  revision?: number;
  hotkeys?: HotkeyConfig;
  keyviewer?: KeyViewerConfig;
}): HotkeyDraftSnapshot {
  return {
    revision: settings.revision,
    hotkeysJson: JSON.stringify(normalizeHotkeys(settings.hotkeys)),
    keyviewerJson: JSON.stringify({ ...DEFAULT_KEYVIEWER, ...settings.keyviewer }),
  };
}

export default function HotkeyTab({ mode = 'hotkeys' }: { mode?: 'hotkeys' | 'keyviewer' }) {
  const { t } = useTranslation(['settings', 'common']);
  const queryClient = useQueryClient();
  const { settings, saveHotkeyConfiguration } = useSettings();
  const addToast = useToastStore((state) => state.addToast);
  const [isSaving, setIsSaving] = useState(false);
  const [draftHotkeys, setDraftHotkeys] = useState<ResolvedHotkeyConfig>(() =>
    settings ? normalizeHotkeys(settings.hotkeys) : normalizeHotkeys(DEFAULT_HOTKEYS),
  );
  const [draftKeyviewer, setDraftKeyviewer] = useState<KeyViewerConfig>(() =>
    settings ? { ...DEFAULT_KEYVIEWER, ...settings.keyviewer } : DEFAULT_KEYVIEWER,
  );
  const [baseline, setBaseline] = useState<HotkeyDraftSnapshot | null>(() =>
    settings ? buildSnapshot(settings) : null,
  );
  const baselineRef = useRef<HotkeyDraftSnapshot | null>(null);
  const isDirtyRef = useRef(false);
  const [captureTarget, setCaptureTarget] = useState<CaptureKeyTarget | null>(null);
  const activeGameId = settings?.active_game_id ?? null;
  const runtimeDiagnosticsQuery = useQuery({
    queryKey: ['keyviewerRuntimeDiagnostics', activeGameId, settings?.revision],
    queryFn: () => commands.getKeyviewerRuntimeDiagnostics(activeGameId!),
    enabled: activeGameId !== null,
  });

  const isDirty = baseline
    ? JSON.stringify(draftHotkeys) !== baseline.hotkeysJson ||
      JSON.stringify(draftKeyviewer) !== baseline.keyviewerJson
    : settings
      ? JSON.stringify(draftHotkeys) !== JSON.stringify(normalizeHotkeys(settings.hotkeys)) ||
        JSON.stringify(draftKeyviewer) !==
          JSON.stringify({ ...DEFAULT_KEYVIEWER, ...settings.keyviewer })
      : false;

  useEffect(() => {
    isDirtyRef.current = isDirty;
  }, [isDirty]);

  useEffect(() => {
    if (!settings) return;
    const nextSnapshot = buildSnapshot(settings);
    const prevSnapshot = baselineRef.current;
    if (
      prevSnapshot &&
      prevSnapshot.revision === nextSnapshot.revision &&
      prevSnapshot.hotkeysJson === nextSnapshot.hotkeysJson &&
      prevSnapshot.keyviewerJson === nextSnapshot.keyviewerJson
    ) {
      return;
    }
    if (prevSnapshot && isDirtyRef.current) {
      return;
    }
    baselineRef.current = nextSnapshot;
    setBaseline(nextSnapshot);
    setDraftHotkeys(normalizeHotkeys(settings.hotkeys));
    setDraftKeyviewer({ ...DEFAULT_KEYVIEWER, ...settings.keyviewer });
  }, [settings]);

  if (!settings) return null;

  const reserved: ReservedBinding[] = [
    { label: t('settings:hotkeys.reserved.package_toggle'), key: 'F6' },
    { label: t('settings:hotkeys.reserved.frame_analysis'), key: 'F8' },
    ...(runtimeDiagnosticsQuery.data?.reload_binding
      ? [
          {
            label: t('settings:hotkeys.runtime.reload_binding'),
            key: runtimeDiagnosticsQuery.data.reload_binding,
          },
        ]
      : []),
  ];
  const conflicts = [
    ...detectConflicts(draftHotkeys, reserved, t),
    ...detectKeyviewerPageConflicts(draftKeyviewer, draftHotkeys, reserved, t),
    ...detectPresetShortcutConflicts(
      draftHotkeys,
      reserved,
      activeGameId,
      draftHotkeys.preset_shortcuts ?? [],
      new Map(),
      t,
    ),
  ];

  const updateHotkey = (patch: Partial<ResolvedHotkeyConfig>) => {
    setDraftHotkeys((current) => ({ ...current, ...patch }));
  };

  const updateKeyviewer = (patch: Partial<KeyViewerConfig>) => {
    setDraftKeyviewer((current) => ({ ...current, ...patch }));
  };

  const save = async () => {
    if (conflicts.length > 0) return;
    setIsSaving(true);
    try {
      const savedSettings = await saveHotkeyConfiguration(
        settings.revision ?? 0,
        draftHotkeys,
        draftKeyviewer,
      );
      const nextSnapshot = buildSnapshot(
        savedSettings ?? {
          revision: settings.revision,
          hotkeys: draftHotkeys,
          keyviewer: draftKeyviewer,
        },
      );
      baselineRef.current = nextSnapshot;
      isDirtyRef.current = false;
      setBaseline(nextSnapshot);
      setDraftHotkeys(normalizeHotkeys(savedSettings?.hotkeys ?? draftHotkeys));
      setDraftKeyviewer({ ...DEFAULT_KEYVIEWER, ...(savedSettings?.keyviewer ?? draftKeyviewer) });
      await runtimeDiagnosticsQuery.refetch();
      if (activeGameId) {
        await publishQueryInvalidations(
          queryClient,
          [['keyviewerPreview', activeGameId]],
          'active',
        );
      }
      addToast('success', t('settings:hotkeys.save_success'));
    } catch (error) {
      addToast('error', t('settings:hotkeys.save_failed', { error: formatAppError(error) }));
    } finally {
      setIsSaving(false);
    }
  };

  const reset = () => {
    setDraftHotkeys(normalizeHotkeys(DEFAULT_HOTKEYS));
    setDraftKeyviewer(DEFAULT_KEYVIEWER);
  };

  return (
    <div className="space-y-4">
      {conflicts.length > 0 && (
        <div
          className="alert alert-warning border-none bg-warning/10 px-3 py-2 text-sm text-warning-content"
          role="alert"
        >
          <AlertTriangle className="h-4 w-4 shrink-0" />
          <div>
            <p className="font-bold">{t('settings:hotkeys.conflicts_title')}</p>
            {conflicts.map((conflict) => (
              <p key={conflict} className="opacity-80">
                {conflict}
              </p>
            ))}
          </div>
        </div>
      )}

      {mode === 'hotkeys' ? (
        <div className="space-y-5">
          <div className="rounded-xl border border-base-content/10 bg-base-200/25 p-4">
            <SettingsSection
              id="hotkeys-settings-heading"
              title={t('settings:hotkeys.title')}
              description={t('settings:hotkeys.desc')}
              action={
                <label className="label cursor-pointer gap-2.5 py-0">
                  <span className="label-text text-xs font-medium">
                    {t('settings:hotkeys.enabled')}
                  </span>
                  <input
                    type="checkbox"
                    className="toggle toggle-primary toggle-sm"
                    checked={draftHotkeys.enabled}
                    onChange={() => updateHotkey({ enabled: !draftHotkeys.enabled })}
                    disabled={isSaving}
                  />
                </label>
              }
            >
              <div>
                <KeyBindingRow
                  label={t('settings:hotkeys.labels.safe_mode')}
                  value={draftHotkeys.safe_mode}
                  defaultValue={DEFAULT_HOTKEYS.safe_mode ?? 'F5'}
                  disabled={isSaving || !draftHotkeys.enabled}
                  recordOnKeyDown
                  onChange={(value) => updateHotkey({ safe_mode: value })}
                />
                <KeyBindingRow
                  label={t('settings:hotkeys.labels.prev_preset')}
                  value={draftHotkeys.prev_preset}
                  defaultValue={DEFAULT_HOTKEYS.prev_preset ?? 'Shift+F5'}
                  disabled={isSaving || !draftHotkeys.enabled}
                  recordOnKeyDown
                  onChange={(value) => updateHotkey({ prev_preset: value })}
                />
                <KeyBindingRow
                  label={t('settings:hotkeys.labels.next_preset')}
                  value={draftHotkeys.next_preset}
                  defaultValue={DEFAULT_HOTKEYS.next_preset ?? 'Ctrl+F5'}
                  disabled={isSaving || !draftHotkeys.enabled}
                  recordOnKeyDown
                  onChange={(value) => updateHotkey({ next_preset: value })}
                />
              </div>
            </SettingsSection>
          </div>

          <div className="rounded-xl border border-base-content/10 bg-base-200/25 p-4">
            <SettingsSection
              id="notification-helper-heading"
              title="Notification helper"
              description="Brief popup banners above the game when switching presets or Safe Mode."
            >
              <SettingsRow
                label={
                  <label htmlFor="game-notification-overlay-enabled" className="cursor-pointer">
                    {t('settings:hotkeys.game_notice_label', 'In-game notifications')}
                  </label>
                }
                description="Show temporary status popups over fullscreen or borderless windows."
                control={
                  <input
                    id="game-notification-overlay-enabled"
                    type="checkbox"
                    className="toggle toggle-primary toggle-sm"
                    checked={draftHotkeys.game_notification_overlay_enabled ?? false}
                    onChange={() =>
                      updateHotkey({
                        game_notification_overlay_enabled:
                          !draftHotkeys.game_notification_overlay_enabled,
                      })
                    }
                    disabled={isSaving}
                  />
                }
              />
            </SettingsSection>
          </div>

          <div className="rounded-xl border border-base-content/10 bg-base-200/25 p-4">
            <OverlayGamepadSection />
          </div>
        </div>
      ) : (
        <KeyViewerSettingsSection
          draftHotkeys={draftHotkeys}
          draftKeyviewer={draftKeyviewer}
          isSaving={isSaving}
          onUpdateHotkey={updateHotkey}
          onUpdateKeyviewer={updateKeyviewer}
          onToggleEnabled={() =>
            setDraftKeyviewer((current) => ({ ...current, enabled: !current.enabled }))
          }
          onCapture={setCaptureTarget}
        />
      )}

      <div
        className={`sticky bottom-3 z-20 flex items-center justify-between gap-3 rounded-xl border px-4 py-2.5 backdrop-blur transition-colors ${
          isDirty || conflicts.length > 0
            ? 'border-primary/35 bg-base-100/95 shadow-lg'
            : 'border-base-300/60 bg-base-100/80'
        }`}
      >
        <span className="text-xs font-medium text-base-content/75">
          {conflicts.length > 0
            ? t('settings:hotkeys.fix_conflicts', 'Resolve shortcut conflicts before saving')
            : isDirty
              ? t('common:status.unsaved_changes', 'Unsaved hotkey changes')
              : t('settings:hotkeys.all_saved', 'All controls saved')}
        </span>
        <div className="flex items-center gap-2">
          <button
            className="btn btn-ghost btn-sm text-base-content/70 hover:text-error"
            type="button"
            onClick={reset}
            disabled={isSaving || !isDirty}
          >
            {t('settings:hotkeys.reset')}
          </button>
          <button
            className="btn btn-primary btn-sm"
            type="button"
            onClick={() => void save()}
            disabled={isSaving || !isDirty || conflicts.length > 0}
          >
            {t('settings:hotkeys.save')}
          </button>
        </div>
      </div>

      {captureTarget && (
        <AdvancedKeybindModal
          isOpen
          initialValue={captureTarget.initialValue}
          objectName={t('settings:hotkeys.viewer_title')}
          folderName={captureTarget.label}
          onClose={() => setCaptureTarget(null)}
          onApply={(keyStr) => {
            captureTarget.onApply(keyStr);
            setCaptureTarget(null);
          }}
        />
      )}
    </div>
  );
}
