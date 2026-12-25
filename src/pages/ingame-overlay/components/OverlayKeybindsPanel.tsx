import { AlertTriangle } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import type { OverlayKeybindsDto } from '@/shared/api/tauri/bindings.gen';
import { KeybindEntryRow } from '@/shared/ui/components/ui/KeybindEntryRow';
import { formatAppError } from '@/shared/lib/appError';

const STATE_COUNT_ONLY_RE = /^\[\d+\s+states?\]$/i;

function sanitizeOverlayCycleSummary(summary: string | null | undefined): string | null {
  if (!summary) return null;
  const trimmed = summary.trim();
  if (!trimmed || STATE_COUNT_ONLY_RE.test(trimmed)) return null;
  return trimmed;
}

function resolveObjectCategoryBadge(folderPath: string): string | null {
  const firstSegment = folderPath.split(/[\\/]/)[0]?.trim() ?? '';
  if (!firstSegment.startsWith('#')) return null;
  const cleaned = firstSegment.slice(1).trim();
  return cleaned || null;
}

interface OverlayKeybindsPanelProps {
  loading: boolean;
  objects: OverlayKeybindsDto['objects'];
  onError: (message: string) => void;
}

export function OverlayKeybindsPanel({ loading, objects, onError }: OverlayKeybindsPanelProps) {
  const { t } = useTranslation(['settings']);

  return (
    <div className="flex-1 overflow-y-auto space-y-2.5">
      {loading ? (
        <p className="py-8 text-center text-xs text-base-content/60">
          {t('settings:overlay_gamepad.keybinds_tab.loading')}
        </p>
      ) : objects.length === 0 ? (
        <p className="py-8 text-center text-xs text-base-content/50">
          {t('settings:overlay_gamepad.keybinds_tab.empty')}
        </p>
      ) : (
        objects.map((obj) => {
          const categoryBadge = resolveObjectCategoryBadge(obj.object_folder_path);
          return (
            <section
              key={obj.object_folder_path}
              className="rounded-lg border border-base-content/10 bg-base-200/40 p-2.5 space-y-1.5"
            >
              <div className="flex items-center justify-between gap-2">
                <div className="flex min-w-0 items-center gap-1.5">
                  {categoryBadge && (
                    <span className="badge badge-ghost badge-xs shrink-0 uppercase">
                      {categoryBadge}
                    </span>
                  )}
                  <span className="truncate text-xs font-semibold text-base-content">
                    {obj.object_name}
                  </span>
                </div>
                {obj.conflict_count > 0 && (
                  <span className="badge badge-warning badge-xs gap-1 shrink-0">
                    <AlertTriangle size={10} />
                    {t('settings:overlay_gamepad.keybinds_tab.object_conflicts', {
                      count: obj.conflict_count,
                    })}
                  </span>
                )}
              </div>
              <div className="space-y-1">
                {obj.entries.map((entry, idx) => (
                  <KeybindEntryRow
                    key={`${entry.mod_folder_path}-${entry.section_name}-${idx}`}
                    modName={entry.mod_name}
                    controlLabel={entry.control_label}
                    controlTitle={entry.section_name}
                    summary={sanitizeOverlayCycleSummary(entry.cycle_summary)}
                    keyBinding={entry.key}
                    backBinding={entry.back}
                    isConflict={entry.is_conflict}
                    conflictBadgeLabel={t('settings:overlay_gamepad.keybinds_tab.conflict_badge')}
                    backPrefix={t('settings:overlay_gamepad.keybinds_tab.back_prefix')}
                    keyStyle="friendly_button"
                    triggerDisabled={typeof commands.overlayPressModHotkey !== 'function'}
                    triggerTitle={() => t('settings:overlay_gamepad.keybinds_tab.press_hint')}
                    onTriggerKey={(binding) => {
                      void commands
                        .overlayPressModHotkey(binding)
                        .catch((err) => onError(formatAppError(err)));
                    }}
                  />
                ))}
              </div>
            </section>
          );
        })
      )}
    </div>
  );
}
