import type { ReactNode } from 'react';
import {
  ArrowDown,
  ArrowLeft,
  ArrowRight,
  ArrowUp,
  CornerDownLeft,
  Delete,
  Mouse,
  Play,
  RotateCcw,
} from 'lucide-react';
import { formatBackHintText, formatKeyTokens } from '@/shared/lib/formatKeyToken';
import { formatKeybindDisplay } from '@/shared/lib/keybindLabels';

const MOUSE_TOKEN_LABELS: Readonly<Record<string, string>> = {
  'Left Click': 'LMB',
  'Right Click': 'RMB',
  'Middle Click': 'MMB',
  'Mouse 4': 'M4',
  'Mouse 5': 'M5',
};

const MODIFIER_TOKENS = new Set([
  'Ctrl',
  'CTRL',
  'LCtrl',
  'RCtrl',
  'Alt',
  'ALT',
  'LAlt',
  'RAlt',
  'Shift',
  'SHIFT',
  'LShift',
  'RShift',
]);

function renderKeyTokenGlyph(token: string) {
  switch (token) {
    case '↑':
      return <ArrowUp size={12} strokeWidth={2.4} aria-hidden="true" />;
    case '↓':
      return <ArrowDown size={12} strokeWidth={2.4} aria-hidden="true" />;
    case '←':
      return <ArrowLeft size={12} strokeWidth={2.4} aria-hidden="true" />;
    case '→':
      return <ArrowRight size={12} strokeWidth={2.4} aria-hidden="true" />;
    case '↵':
      return <CornerDownLeft size={12} strokeWidth={2.2} aria-hidden="true" />;
    case 'Backspace':
      return <Delete size={12} strokeWidth={2.1} aria-hidden="true" />;
    default: {
      const mouseShort = MOUSE_TOKEN_LABELS[token];
      if (mouseShort) {
        return (
          <>
            <Mouse size={11} strokeWidth={2.2} aria-hidden="true" />
            <span>{mouseShort}</span>
          </>
        );
      }
      return <span>{token}</span>;
    }
  }
}

function VisualKeycapTokens({
  binding,
  fallbackDisplay,
  compact = false,
}: {
  binding: string;
  fallbackDisplay: string;
  compact?: boolean;
}) {
  const tokens = formatKeyTokens(binding);
  const displayTokens = tokens.length > 0 ? tokens : [fallbackDisplay];

  return (
    <span className="inline-flex items-center gap-1">
      {displayTokens.map((token, idx) => {
        const isModifier = MODIFIER_TOKENS.has(token);
        const capClass = isModifier
          ? 'border-primary/35 bg-primary/12 text-primary font-semibold'
          : 'border-base-content/25 border-b-2 bg-base-100 text-base-content font-bold shadow-2xs';
        const sizeClass = compact ? 'px-1 py-0.5 text-[10px]' : 'px-1.5 py-0.5 text-[11px]';
        return (
          <span key={`${token}-${idx}`} className="inline-flex items-center gap-0.5">
            {idx > 0 && (
              <span className="text-[10px] font-normal text-base-content/45" aria-hidden="true">
                +
              </span>
            )}
            <kbd
              className={`inline-flex items-center gap-1 rounded border font-mono leading-none ${capClass} ${sizeClass}`}
            >
              {renderKeyTokenGlyph(token)}
            </kbd>
          </span>
        );
      })}
    </span>
  );
}

interface KeybindEntryRowProps {
  /** Primary control label (e.g. cleaned section name or control label). */
  controlLabel: string;
  controlTitle?: string;
  /** Optional mod name shown inline before `controlLabel` (e.g. in ungrouped/object lists). */
  modName?: string;
  summary?: string | null;
  keyBinding?: string | null;
  backBinding?: string | null;
  isConflict?: boolean;
  conflictBadgeLabel?: string;
  backPrefix?: string;
  /** Optional inline editor replacing key display when active. */
  keySlotOverride?: ReactNode;
  keyShareSlot?: ReactNode;
  backShareSlot?: ReactNode;
  /** When `'friendly_button'`, key renders as a single clickable button with friendly hint. */
  keyStyle?: 'tokens' | 'friendly_button';
  triggerDisabled?: boolean;
  triggerTitle?: (binding: string) => string;
  onTriggerKey?: (binding: string, role: 'key' | 'back') => void;
}

/**
 * Shared keybind row used across Keysheet and In-Game Overlay Keybinds lists
 * so conflict states, friendly keycaps, and remote hotkey triggers stay consistent.
 */
export function KeybindEntryRow({
  controlLabel,
  controlTitle,
  modName,
  summary,
  keyBinding,
  backBinding,
  isConflict = false,
  conflictBadgeLabel,
  backPrefix,
  keySlotOverride,
  keyShareSlot,
  backShareSlot,
  keyStyle = 'tokens',
  triggerDisabled = false,
  triggerTitle,
  onTriggerKey,
}: KeybindEntryRowProps) {
  const friendlyKey = keyBinding ? formatKeybindDisplay(keyBinding) : null;
  const friendlyBack = backBinding ? formatKeybindDisplay(backBinding) : null;

  return (
    <div
      className={`flex flex-wrap items-center justify-between gap-2 rounded-md border px-2.5 py-1.5 text-xs ${
        isConflict ? 'border-warning/40 bg-warning/10' : 'border-base-content/10 bg-base-100/70'
      }`}
    >
      <div className="min-w-0 flex-1 space-y-0.5">
        <div className="flex min-w-0 flex-wrap items-center gap-1.5">
          {modName && (
            <>
              <span className="truncate font-medium text-base-content">{modName}</span>
              <span className="text-base-content/45">·</span>
            </>
          )}
          <span
            className={`truncate ${modName ? 'text-base-content/80' : 'font-medium text-base-content/90'}`}
            title={controlTitle}
          >
            {controlLabel}
          </span>
          {isConflict && conflictBadgeLabel && (
            <span className="badge badge-warning badge-xs shrink-0">{conflictBadgeLabel}</span>
          )}
        </div>
        {summary && (
          <p className="truncate font-mono text-[11px] text-base-content/60">{summary}</p>
        )}
      </div>

      <div className="flex shrink-0 items-center gap-1.5">
        {keySlotOverride ?? (
          <>
            {keyStyle === 'friendly_button' && friendlyKey ? (
              <button
                type="button"
                disabled={!keyBinding || triggerDisabled}
                aria-label={
                  friendlyKey.hasFriendlyHint
                    ? `${friendlyKey.display} (${friendlyKey.raw})`
                    : friendlyKey.display
                }
                title={keyBinding && triggerTitle ? triggerTitle(keyBinding) : friendlyKey.raw}
                onClick={() => {
                  if (keyBinding && onTriggerKey) {
                    onTriggerKey(keyBinding, 'key');
                  }
                }}
                className="btn btn-xs btn-ghost h-auto min-h-6 gap-1 px-1 py-0.5 hover:bg-base-content/10"
              >
                <VisualKeycapTokens binding={keyBinding!} fallbackDisplay={friendlyKey.display} />
              </button>
            ) : (
              keyBinding && (
                <>
                  {formatKeyTokens(keyBinding).map((token, tokenIdx) => (
                    <kbd key={`k-${tokenIdx}`} className="kbd kbd-xs font-mono" title={keyBinding}>
                      {token}
                    </kbd>
                  ))}
                  {keyShareSlot}
                  {keyBinding.trim() && onTriggerKey && (
                    <button
                      type="button"
                      className="btn btn-ghost btn-xs btn-square h-5 min-h-5 w-5"
                      disabled={triggerDisabled}
                      onClick={() => onTriggerKey(keyBinding.trim(), 'key')}
                      aria-label={
                        triggerTitle ? triggerTitle(keyBinding.trim()) : keyBinding.trim()
                      }
                      title={triggerTitle ? triggerTitle(keyBinding.trim()) : keyBinding.trim()}
                    >
                      <Play size={10} aria-hidden="true" />
                    </button>
                  )}
                </>
              )
            )}
          </>
        )}

        {keyStyle === 'friendly_button' && friendlyBack && backBinding && (
          <span
            title={friendlyBack.raw}
            aria-label={`${backPrefix ?? ''}${friendlyBack.display}`}
            className="inline-flex items-center gap-1 font-mono text-[11px] text-base-content/55"
          >
            {keyBinding ? (
              <span>/ {formatBackHintText(keyBinding, backBinding)}</span>
            ) : (
              <>
                <RotateCcw size={10} aria-hidden="true" />
                <VisualKeycapTokens
                  binding={backBinding}
                  fallbackDisplay={friendlyBack.display}
                  compact
                />
              </>
            )}
          </span>
        )}

        {keyStyle === 'tokens' && backBinding && (
          <>
            <span className="text-[11px] text-base-content/50">/</span>
            {keyBinding ? (
              <span className="font-mono text-[11px] text-base-content/60" title={backBinding}>
                {formatBackHintText(keyBinding, backBinding)}
              </span>
            ) : (
              formatKeyTokens(backBinding).map((token, tokenIdx) => (
                <kbd key={`b-${tokenIdx}`} className="kbd kbd-xs font-mono" title={backBinding}>
                  {token}
                </kbd>
              ))
            )}
            {backShareSlot}
            {backBinding.trim() && onTriggerKey && (
              <button
                type="button"
                className="btn btn-ghost btn-xs btn-square h-5 min-h-5 w-5"
                disabled={triggerDisabled}
                onClick={() => onTriggerKey(backBinding.trim(), 'back')}
                aria-label={triggerTitle ? triggerTitle(backBinding.trim()) : backBinding.trim()}
                title={triggerTitle ? triggerTitle(backBinding.trim()) : backBinding.trim()}
              >
                <Play size={10} aria-hidden="true" />
              </button>
            )}
          </>
        )}
      </div>
    </div>
  );
}
