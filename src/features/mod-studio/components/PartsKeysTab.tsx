import { useState } from 'react';
import { Eye, EyeOff, KeyRound, Loader2, RotateCcw, Save, ShieldCheck } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type {
  ModPreferenceKeySummaryDto,
  ModPreferencesDto,
} from '@/shared/api/tauri/bindings.gen';
import { formatKeybindDisplay } from '@/shared/lib/keybindLabels';
import { AdvancedKeybindModal } from '@/shared/ui/keybind';

interface PartsKeysTabProps {
  prefs: ModPreferencesDto | null;
  loading: boolean;
  busy: boolean;
  drafts: Record<string, string>;
  dirtyCount: number;
  recordingTarget: { section: string; field: 'key' | 'back' } | null;
  onStartRecord: (target: { section: string; field: 'key' | 'back' } | null) => void;
  onRebindKey?: (cycle: ModPreferenceKeySummaryDto, nextKey: string, field: 'key' | 'back') => void;
  onChangeDraft: (varName: string, value: string, baseline: string) => void;
  onSaveDefaults: () => void;
  onEnablePersist: () => void;
  onRestoreOrig: () => void;
  onApplyKeybindGuard?: (options: {
    slotGuardExpr: string | null;
    injectObjectDetected: boolean;
    scopeKeybinds: boolean;
  }) => void;
}

export function PartsKeysTab({
  prefs,
  loading,
  busy,
  drafts,
  dirtyCount,
  recordingTarget,
  onStartRecord,
  onRebindKey,
  onChangeDraft,
  onSaveDefaults,
  onEnablePersist,
  onRestoreOrig,
  onApplyKeybindGuard,
}: PartsKeysTabProps) {
  const { t } = useTranslation('common');
  const [modalTarget, setModalTarget] = useState<{
    cycle: ModPreferenceKeySummaryDto;
    field: 'key' | 'back';
  } | null>(null);

  if (loading && !prefs) {
    return (
      <div className="flex items-center justify-center gap-2 rounded-xl border border-base-content/10 bg-base-200/30 py-8 text-xs opacity-70">
        <Loader2 size={14} className="animate-spin" aria-hidden="true" />
        {t('glossy_skin.scanning')}
      </div>
    );
  }

  const variables = prefs?.variables ?? [];
  const keyCycles = prefs?.key_cycles.filter((k) => !k.is_disable_binding) ?? [];

  if (variables.length === 0 && keyCycles.length === 0) {
    return (
      <div className="rounded-xl border border-base-content/10 bg-base-200/30 p-4 text-center text-xs opacity-70">
        {t('glossy_skin.parts_empty')}
      </div>
    );
  }

  return (
    <div className="flex flex-col gap-3">
      {prefs && prefs.unpersisted_count > 0 && (
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-warning/30 bg-warning/10 px-3 py-2 text-[11px]">
          <span className="opacity-90">
            {t('glossy_skin.parts_persist_hint', { count: prefs.unpersisted_count })}
          </span>
          <button
            type="button"
            className="btn btn-warning btn-xs gap-1"
            disabled={busy}
            onClick={onEnablePersist}
          >
            <ShieldCheck size={12} aria-hidden="true" />
            {t('glossy_skin.parts_enable_persist')}
          </button>
        </div>
      )}

      {/* Default Outfit / Parts State */}
      {variables.length > 0 && (
        <div className="flex flex-col gap-3 rounded-2xl border border-base-content/10 bg-base-200/35 p-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="text-[13px] font-semibold">
              {t('glossy_skin.parts_defaults_title')}
            </span>
            <div className="flex items-center gap-1.5">
              {prefs?.has_orig_backup && (
                <button
                  type="button"
                  className="btn btn-ghost btn-xs gap-1 text-error"
                  disabled={busy}
                  onClick={onRestoreOrig}
                >
                  <RotateCcw size={11} aria-hidden="true" />
                  {t('glossy_skin.parts_restore_ini')}
                </button>
              )}
              <button
                type="button"
                className="btn btn-primary btn-xs gap-1"
                disabled={busy || dirtyCount === 0}
                onClick={onSaveDefaults}
              >
                {busy ? (
                  <Loader2 size={11} className="animate-spin" aria-hidden="true" />
                ) : (
                  <Save size={11} aria-hidden="true" />
                )}
                {dirtyCount > 0
                  ? t('glossy_skin.parts_save_defaults_count', { count: dirtyCount })
                  : t('glossy_skin.parts_save_defaults')}
              </button>
            </div>
          </div>

          <div className="max-h-60 divide-y divide-base-content/10 overflow-y-auto rounded-xl border border-base-content/10 bg-base-100/50">
            {variables.map((v) => {
              const baseline = v.default_value;
              const value = drafts[v.var_name] ?? baseline;
              const isDirty = drafts[v.var_name] !== undefined;
              const isOn = value !== '0' && value.toLowerCase() !== 'false';
              return (
                <div
                  key={v.var_name}
                  className={`flex flex-wrap items-center justify-between gap-2.5 px-3.5 py-2.5 text-xs ${
                    isDirty ? 'bg-primary/5' : ''
                  }`}
                >
                  <div className="flex min-w-0 items-center gap-2">
                    {v.control_kind === 'toggle' && (
                      <button
                        type="button"
                        disabled={busy}
                        aria-label={
                          isOn
                            ? t('glossy_skin.parts_hide_part', { name: v.display_label })
                            : t('glossy_skin.parts_show_part', { name: v.display_label })
                        }
                        className={`btn btn-ghost btn-xs h-6 min-h-6 w-6 px-0 ${
                          isOn ? 'text-success' : 'opacity-45'
                        }`}
                        onClick={() => onChangeDraft(v.var_name, isOn ? '0' : '1', baseline)}
                      >
                        {isOn ? (
                          <Eye size={13} aria-hidden="true" />
                        ) : (
                          <EyeOff size={13} aria-hidden="true" />
                        )}
                      </button>
                    )}
                    <div className="min-w-0">
                      <div className="truncate font-medium">{v.display_label}</div>
                      {v.key_binding && (
                        <div className="text-[10px] opacity-55">
                          <span className="font-mono">{v.key_binding}</span>
                        </div>
                      )}
                    </div>
                  </div>

                  {v.control_kind === 'toggle' ? (
                    <button
                      type="button"
                      disabled={busy}
                      className={`btn btn-xs h-6 min-h-6 px-2.5 ${
                        isOn ? 'btn-success btn-outline' : 'btn-ghost border border-base-content/15'
                      }`}
                      onClick={() => onChangeDraft(v.var_name, isOn ? '0' : '1', baseline)}
                    >
                      {isOn ? t('glossy_skin.parts_state_on') : t('glossy_skin.parts_state_off')}
                    </button>
                  ) : v.control_kind === 'cycle' && v.allowed_options.length > 0 ? (
                    <div className="flex flex-wrap items-center gap-1">
                      {v.allowed_options.map((opt) => (
                        <button
                          key={opt.value}
                          type="button"
                          disabled={busy}
                          className={`btn btn-xs h-6 min-h-6 px-2 ${
                            value === opt.value
                              ? 'btn-primary'
                              : 'btn-ghost border border-base-content/15'
                          }`}
                          onClick={() => onChangeDraft(v.var_name, opt.value, baseline)}
                        >
                          {opt.label ?? opt.value}
                        </button>
                      ))}
                    </div>
                  ) : (
                    <input
                      type={v.control_kind === 'number' ? 'number' : 'text'}
                      value={value}
                      disabled={busy}
                      aria-label={v.display_label}
                      className="input input-bordered input-xs h-6 w-24 px-2 font-mono text-[10px]"
                      onChange={(e) => onChangeDraft(v.var_name, e.target.value, baseline)}
                    />
                  )}
                </div>
              );
            })}
          </div>
        </div>
      )}

      {/* Visual Key Recorder */}
      {keyCycles.length > 0 && (
        <div className="flex flex-col gap-3 rounded-2xl border border-base-content/10 bg-base-200/35 p-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="inline-flex items-center gap-1.5 text-[13px] font-semibold">
              <KeyRound size={13} aria-hidden="true" />
              {t('glossy_skin.parts_keys_title')}
            </span>
            <span className="text-[11px] opacity-65">{t('glossy_skin.parts_keys_hint')}</span>
          </div>
          <div className="max-h-60 divide-y divide-base-content/10 overflow-y-auto rounded-xl border border-base-content/10 bg-base-100/50">
            {keyCycles.map((cycle) => {
              const isRecordingKey =
                recordingTarget?.section === cycle.section_name && recordingTarget.field === 'key';
              const isRecordingBack =
                recordingTarget?.section === cycle.section_name && recordingTarget.field === 'back';
              return (
                <div
                  key={cycle.section_name}
                  className="flex flex-wrap items-center justify-between gap-2.5 px-3.5 py-2.5 text-xs"
                >
                  <div className="min-w-0">
                    <div className="truncate font-medium">{cycle.display_label}</div>
                    {cycle.value_summary && (
                      <div className="truncate text-[10px] opacity-55">{cycle.value_summary}</div>
                    )}
                  </div>
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="badge badge-outline badge-xs font-mono">
                      {cycle.key ? formatKeybindDisplay(cycle.key).display : '-'}
                    </span>
                    <button
                      type="button"
                      disabled={busy}
                      className={`btn btn-xs h-6 min-h-6 px-2 text-[10px] ${
                        isRecordingKey ? 'btn-warning animate-pulse' : 'btn-outline'
                      }`}
                      onClick={() => {
                        if (onRebindKey) {
                          setModalTarget({ cycle, field: 'key' });
                        } else {
                          onStartRecord(
                            isRecordingKey ? null : { section: cycle.section_name, field: 'key' },
                          );
                        }
                      }}
                    >
                      {isRecordingKey
                        ? t('glossy_skin.parts_recording_key')
                        : t('glossy_skin.parts_record_key')}
                    </button>
                    {cycle.back && (
                      <button
                        type="button"
                        disabled={busy}
                        title={t('glossy_skin.parts_record_back')}
                        aria-label={t('glossy_skin.parts_record_back')}
                        className={`btn btn-xs h-6 min-h-6 px-2 font-mono text-[10px] ${
                          isRecordingBack
                            ? 'btn-warning animate-pulse'
                            : 'btn-ghost border border-base-content/15'
                        }`}
                        onClick={() => {
                          if (onRebindKey) {
                            setModalTarget({ cycle, field: 'back' });
                          } else {
                            onStartRecord(
                              isRecordingBack
                                ? null
                                : { section: cycle.section_name, field: 'back' },
                            );
                          }
                        }}
                      >
                        {isRecordingBack
                          ? t('glossy_skin.parts_recording_key')
                          : `← ${formatKeybindDisplay(cycle.back).display}`}
                      </button>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      )}

      {onApplyKeybindGuard && keyCycles.length > 0 && (
        <div className="flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-base-content/10 bg-base-200/35 px-4 py-3 text-xs">
          <div className="min-w-0 flex-1 space-y-0.5">
            <div className="inline-flex items-center gap-1.5 text-[13px] font-semibold">
              <ShieldCheck size={13} aria-hidden="true" />
              {t('glossy_skin.parts_guard_title', 'Prevent hotkey conflicts')}
            </div>
            <p className="text-[11px] opacity-65">
              {t(
                'glossy_skin.parts_guard_desc',
                "Only trigger this mod's shortcuts while it's active on screen. Safe backup created automatically.",
              )}
            </p>
          </div>
          <button
            type="button"
            className="btn btn-outline btn-xs shrink-0 gap-1"
            disabled={busy}
            onClick={() =>
              onApplyKeybindGuard({
                slotGuardExpr: null,
                injectObjectDetected: true,
                scopeKeybinds: true,
              })
            }
          >
            <ShieldCheck size={12} aria-hidden="true" />
            {t('glossy_skin.parts_guard_apply', 'Protect Shortcuts')}
          </button>
        </div>
      )}

      {onRebindKey && (
        <AdvancedKeybindModal
          isOpen={modalTarget !== null}
          initialValue={
            modalTarget
              ? ((modalTarget.field === 'back' ? modalTarget.cycle.back : modalTarget.cycle.key) ??
                '')
              : ''
          }
          objectName={modalTarget?.cycle.display_label}
          onClose={() => setModalTarget(null)}
          onApply={(formatted) => {
            if (modalTarget) {
              onRebindKey(modalTarget.cycle, formatted, modalTarget.field);
            }
            setModalTarget(null);
          }}
        />
      )}
    </div>
  );
}
