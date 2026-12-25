import { ArrowRight, Keyboard } from 'lucide-react';
import { useTranslation } from 'react-i18next';

interface OverlayFocusedDetailsProps {
  modName: string;
  readme: string | null;
  note: string | null;
  onJumpToKeybinds: () => void;
}

export function OverlayFocusedDetails({
  modName,
  readme,
  note,
  onJumpToKeybinds,
}: OverlayFocusedDetailsProps) {
  const { t } = useTranslation(['settings']);

  return (
    <div className="max-h-40 shrink-0 overflow-y-auto rounded-lg border border-base-content/10 bg-base-200/50 p-2.5 text-xs space-y-2">
      <div className="flex items-center justify-between gap-2">
        <span className="font-semibold truncate">{modName}</span>
        <button
          type="button"
          className="btn btn-xs btn-ghost gap-1 shrink-0 text-primary"
          onClick={onJumpToKeybinds}
        >
          <Keyboard size={11} aria-hidden="true" />
          <span>{t('settings:overlay_gamepad.hints.view_keybinds', 'View keybinds')}</span>
          <ArrowRight size={11} aria-hidden="true" />
        </button>
      </div>
      {note && (
        <div className="rounded border border-primary/20 bg-primary/5 px-2 py-1 text-[11px] text-base-content/85">
          {note}
        </div>
      )}
      {readme && (
        <pre className="whitespace-pre-wrap break-words font-sans text-[11px] leading-relaxed text-base-content/75">
          {readme}
        </pre>
      )}
      {!readme && !note && (
        <p className="text-[11px] text-base-content/50">
          {t(
            'settings:overlay_gamepad.hints.no_info',
            'No personal note or README found for this mod.',
          )}
        </p>
      )}
    </div>
  );
}
