import { useEffect, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { Gamepad2, MonitorUp } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import type { OverlayLayoutMode } from '@/shared/api/tauri/bindings.gen';
import { InputGlyph } from '@/shared/ui/components/InputGlyph';
import { SettingsRow, SettingsSection } from '../SettingsLayout';
import { useToastStore } from '@/shared/ui/toast';
import { useAppStore } from '@/app/store';
import { useSettingsValue } from '@/entities/settings';
import { formatAppError } from '@/shared/lib/appError';
import { formatOsShortcutFromKeyEvent } from '@/shared/lib/keybindLabels';
import { publishQueryInvalidations } from '@/shared/lib/queryRefresh';

function normalizeShortcutKey(value: string | undefined): string {
  return (value ?? '').replace(/\s+/g, '').toLowerCase();
}

export function OverlayGamepadSection() {
  const queryClient = useQueryClient();
  const { settings } = useSettingsValue();
  const { t } = useTranslation(['settings', 'common']);
  const [overlayEnabled, setOverlayEnabled] = useState(false);
  const [overlayShortcut, setOverlayShortcut] = useState('Alt+W');
  const [gamepadEnabled, setGamepadEnabled] = useState(false);
  const [toggleCombo, setToggleCombo] = useState('Back+Start');
  const [filterCombo, setFilterCombo] = useState('Back+A');
  const [vibrationEnabled, setVibrationEnabled] = useState(true);
  const [deadzone, setDeadzone] = useState(8000);
  const [width, setWidth] = useState(1120);
  const [height, setHeight] = useState(680);
  const [posX, setPosX] = useState<number | null>(null);
  const [posY, setPosY] = useState<number | null>(null);
  const [autoPin, setAutoPin] = useState(true);
  const [layoutMode, setLayoutMode] = useState<OverlayLayoutMode>('compact_grid');
  const [revision, setRevision] = useState(0);
  const [savedSignature, setSavedSignature] = useState('');
  const [loadError, setLoadError] = useState<string | null>(null);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [isSaving, setIsSaving] = useState(false);

  const currentSignature = JSON.stringify({
    overlayEnabled,
    overlayShortcut: overlayShortcut.trim(),
    autoPin,
    gamepadEnabled,
    toggleCombo: toggleCombo.trim(),
    filterCombo: filterCombo.trim(),
    vibrationEnabled,
    deadzone,
  });
  const overlayDirty = Boolean(savedSignature) && currentSignature !== savedSignature;

  useEffect(() => {
    let active = true;
    void commands
      .getOverlayState()
      .then((state) => {
        if (!active) return;
        setRevision(state.revision);
        setOverlayEnabled(state.overlay.enabled);
        setOverlayShortcut(state.overlay.shortcut);
        setWidth(state.overlay.width);
        setHeight(state.overlay.height);
        setPosX(state.overlay.x);
        setPosY(state.overlay.y);
        const nextAutoPin = state.overlay.auto_pin ?? true;
        setAutoPin(nextAutoPin);
        setLayoutMode(state.overlay.layout_mode ?? 'compact_grid');
        setGamepadEnabled(state.gamepad.enabled);
        setToggleCombo(state.gamepad.toggle_overlay_combo);
        setFilterCombo(state.gamepad.filter_active_combo);
        setVibrationEnabled(state.gamepad.vibration_enabled);
        setDeadzone(state.gamepad.deadzone);
        setSavedSignature(
          JSON.stringify({
            overlayEnabled: state.overlay.enabled,
            overlayShortcut: state.overlay.shortcut.trim(),
            autoPin: nextAutoPin,
            gamepadEnabled: state.gamepad.enabled,
            toggleCombo: state.gamepad.toggle_overlay_combo.trim(),
            filterCombo: state.gamepad.filter_active_combo.trim(),
            vibrationEnabled: state.gamepad.vibration_enabled,
            deadzone: state.gamepad.deadzone,
          }),
        );
        setLoadError(null);
      })
      .catch((err) => {
        if (active) setLoadError(formatAppError(err));
      });
    return () => {
      active = false;
    };
  }, []);

  // Keep optimistic-lock revision aligned when other Settings sections save while clean.
  useEffect(() => {
    if (typeof settings?.revision !== 'number') return;
    if (!overlayDirty) {
      setRevision(settings.revision);
    }
  }, [settings?.revision, overlayDirty]);

  const normalizedOverlayKey = normalizeShortcutKey(overlayShortcut);
  const conflictingHotkeyLabel =
    overlayEnabled && settings?.hotkeys?.enabled !== false && normalizedOverlayKey
      ? ((
          [
            [settings?.hotkeys?.safe_mode, t('settings:hotkeys.labels.safe_mode')],
            [settings?.hotkeys?.next_preset, t('settings:hotkeys.labels.next_preset')],
            [settings?.hotkeys?.prev_preset, t('settings:hotkeys.labels.prev_preset')],
            [settings?.hotkeys?.toggle_overlay, t('settings:hotkeys.labels.toggle_overlay')],
          ] as const
        ).find(([binding]) => normalizeShortcutKey(binding) === normalizedOverlayKey)?.[1] ?? null)
      : null;

  const hasInvalidBinding =
    !overlayShortcut.trim() ||
    Boolean(conflictingHotkeyLabel) ||
    (gamepadEnabled && (!toggleCombo.trim() || !filterCombo.trim()));

  const persist = async () => {
    if (hasInvalidBinding) return;
    setIsSaving(true);
    setSaveError(null);
    try {
      const updated = await commands.saveOverlayGamepadConfig(
        revision,
        {
          enabled: overlayEnabled,
          shortcut: overlayShortcut.trim(),
          width,
          height,
          x: posX,
          y: posY,
          // Game matching and outside-game picker stay smart & automatic behind the scenes.
          auto_switch_game: true,
          fallback_picker_outside_game: true,
          auto_pin: autoPin,
          layout_mode: layoutMode,
        },
        {
          enabled: gamepadEnabled,
          toggle_overlay_combo: toggleCombo.trim(),
          filter_active_combo: filterCombo.trim(),
          vibration_enabled: vibrationEnabled,
          deadzone,
        },
      );
      setRevision(updated.revision);
      setSavedSignature(currentSignature);
      void publishQueryInvalidations(queryClient, [['settings']], 'active');
      useToastStore.getState().addToast('success', t('settings:overlay_gamepad.saved'));
    } catch (err) {
      const message = formatAppError(err);
      setSaveError(message);
      // Sync latest revision silently so retries work immediately after a conflict/error.
      void commands
        .getOverlayState()
        .then((latest) => {
          setRevision(latest.revision);
          setWidth(latest.overlay.width);
          setHeight(latest.overlay.height);
          setPosX(latest.overlay.x);
          setPosY(latest.overlay.y);
        })
        .catch(() => {
          // Keep current draft and original error message.
        });
      useToastStore.getState().addToast('error', message);
    } finally {
      setIsSaving(false);
    }
  };

  return (
    <SettingsSection
      id="overlay-gamepad-heading"
      title="Floating Mod Window & Gamepad"
      description="Standalone overlay window (separate from popup notifications) for toggling mods in game, with optional XInput controller support."
      action={
        <button
          type="button"
          className="btn btn-xs btn-outline gap-1.5"
          disabled={!overlayEnabled || isSaving}
          onClick={() => {
            void commands.toggleIngameOverlay().catch((err) => {
              useToastStore.getState().addToast('error', formatAppError(err));
            });
          }}
        >
          <MonitorUp size={13} aria-hidden="true" />
          {t('settings:overlay_gamepad.open_overlay')}
        </button>
      }
    >
      <div className="space-y-2">
        {loadError && <p className="text-xs text-error">{loadError}</p>}
        <SettingsRow
          label={t('settings:overlay_gamepad.overlay_enabled')}
          description={t('settings:overlay_gamepad.overlay_enabled_desc')}
          control={
            <input
              type="checkbox"
              className="toggle toggle-primary toggle-sm"
              checked={overlayEnabled}
              onChange={(e) => {
                setOverlayEnabled(e.target.checked);
                setSaveError(null);
              }}
              disabled={isSaving}
            />
          }
        />

        <SettingsRow
          label={t('settings:overlay_gamepad.overlay_shortcut')}
          description={<InputGlyph chord={overlayShortcut} />}
          control={
            <input
              type="text"
              className="input input-bordered input-xs w-32 text-center font-mono"
              value={overlayShortcut}
              placeholder="Alt+W"
              onKeyDown={(event) => {
                const combo = formatOsShortcutFromKeyEvent(event);
                if (!combo) return;
                event.preventDefault();
                setOverlayShortcut(combo);
                setSaveError(null);
              }}
              onChange={(e) => {
                setOverlayShortcut(e.target.value);
                setSaveError(null);
              }}
              disabled={isSaving}
            />
          }
        />

        {conflictingHotkeyLabel && (
          <p role="alert" className="text-xs text-warning">
            {t('settings:overlay_gamepad.shortcut_conflict', {
              shortcut: overlayShortcut.trim(),
              label: conflictingHotkeyLabel,
              defaultValue:
                'Shortcut "{{shortcut}}" conflicts with {{label}}. Pick another key combo.',
            })}
          </p>
        )}

        {saveError && (
          <p role="alert" className="text-xs text-error">
            {saveError}
          </p>
        )}

        <SettingsRow
          label={t('settings:overlay_gamepad.auto_pin', 'Keep open when clicking outside')}
          description={t(
            'settings:overlay_gamepad.auto_pin_desc',
            'Turn off to hide the window automatically when you return to your game.',
          )}
          control={
            <input
              type="checkbox"
              className="toggle toggle-primary toggle-sm"
              checked={autoPin}
              onChange={(e) => setAutoPin(e.target.checked)}
              disabled={isSaving}
            />
          }
        />

        {(posX !== null || posY !== null) && (
          <SettingsRow
            label={t('settings:overlay_gamepad.reset_position', 'Window position')}
            control={
              <button
                type="button"
                className="btn btn-outline btn-xs"
                disabled={isSaving}
                onClick={() => {
                  void commands
                    .resetOverlayPosition()
                    .then(() => {
                      setPosX(null);
                      setPosY(null);
                      useToastStore
                        .getState()
                        .addToast(
                          'success',
                          t(
                            'settings:overlay_gamepad.reset_position_done',
                            'Window moved back to center.',
                          ),
                        );
                    })
                    .catch((err) => {
                      useToastStore.getState().addToast('error', formatAppError(err));
                    });
                }}
              >
                {t('settings:overlay_gamepad.reset_position_btn', 'Center window')}
              </button>
            }
          />
        )}

        <SettingsRow
          label={t('settings:overlay_gamepad.gamepad_enabled')}
          description={
            <span className="inline-flex items-center gap-1.5">
              <Gamepad2 size={12} aria-hidden="true" />
              {t('settings:overlay_gamepad.gamepad_enabled_desc')}
            </span>
          }
          control={
            <input
              type="checkbox"
              className="toggle toggle-secondary toggle-sm"
              checked={gamepadEnabled}
              onChange={(e) => setGamepadEnabled(e.target.checked)}
              disabled={isSaving}
            />
          }
        />

        {gamepadEnabled && (
          <details className="rounded-lg border border-base-300/70 bg-base-200/20 px-3 py-2">
            <summary className="cursor-pointer select-none text-xs font-medium text-base-content/80">
              {t('settings:overlay_gamepad.customize_gamepad_summary')}
            </summary>
            <div className="mt-2 space-y-1">
              <SettingsRow
                label={t('settings:overlay_gamepad.toggle_combo')}
                description={<InputGlyph chord={toggleCombo} />}
                control={
                  <input
                    type="text"
                    className="input input-bordered input-xs w-36 font-mono"
                    value={toggleCombo}
                    onChange={(e) => setToggleCombo(e.target.value)}
                    disabled={isSaving}
                  />
                }
              />
              <SettingsRow
                label={t('settings:overlay_gamepad.filter_combo')}
                description={<InputGlyph chord={filterCombo} />}
                control={
                  <input
                    type="text"
                    className="input input-bordered input-xs w-36 font-mono"
                    value={filterCombo}
                    onChange={(e) => setFilterCombo(e.target.value)}
                    disabled={isSaving}
                  />
                }
              />
              <SettingsRow
                label={t('settings:overlay_gamepad.deadzone')}
                description={<span className="font-mono tabular-nums">{deadzone}</span>}
                control={
                  <input
                    type="range"
                    min={2000}
                    max={24000}
                    step={500}
                    className="range range-xs range-secondary w-36"
                    value={deadzone}
                    onChange={(e) => setDeadzone(Number(e.target.value))}
                    disabled={isSaving}
                  />
                }
              />
              <SettingsRow
                label={t('settings:overlay_gamepad.vibration')}
                control={
                  <input
                    type="checkbox"
                    className="toggle toggle-xs"
                    checked={vibrationEnabled}
                    onChange={(e) => setVibrationEnabled(e.target.checked)}
                    disabled={isSaving}
                  />
                }
              />
            </div>
          </details>
        )}

        <div className="flex flex-wrap items-center justify-between gap-2 pt-2">
          {overlayEnabled && !settings?.tray?.close_to_tray ? (
            <button
              type="button"
              className="link link-primary text-[11px]"
              onClick={() => {
                const store = useAppStore.getState();
                store.setSettingsTab('general');
                store.setWorkspaceView('settings');
              }}
            >
              {t('settings:overlay_gamepad.tray_hint_link')}
            </button>
          ) : (
            <span />
          )}
          <button
            type="button"
            className="btn btn-primary btn-xs"
            disabled={isSaving || hasInvalidBinding || !overlayDirty}
            onClick={() => void persist()}
          >
            {t('settings:overlay_gamepad.save_btn')}
          </button>
        </div>
      </div>
    </SettingsSection>
  );
}
