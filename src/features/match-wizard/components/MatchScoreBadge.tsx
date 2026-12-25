import { AlertTriangle } from 'lucide-react';
import { useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { useTranslation } from 'react-i18next';

import type {
  ConfidenceTier,
  DestinationMatchMethod,
} from '../../../shared/api/tauri/bindings.gen';
import { confidenceDotClass, confidenceTextClass } from '../utils/importBatchDisplay';

type Props = {
  score: number;
  tier: ConfidenceTier;
  destinationName: string;
  method: DestinationMatchMethod;
  manual: boolean;
  categoryWarning: boolean;
};

export function MatchScoreBadge({
  categoryWarning,
  destinationName,
  manual,
  method,
  score,
  tier,
}: Props) {
  const { t } = useTranslation('match_wizard');
  const anchorRef = useRef<HTMLButtonElement>(null);
  const [position, setPosition] = useState<{
    left: number;
    top: number;
    container: HTMLElement;
  } | null>(null);

  const show = () => {
    const anchor = anchorRef.current;
    if (!anchor) return;
    const rect = anchor.getBoundingClientRect();
    const width = 256;
    const estimatedHeight = categoryWarning || manual ? 108 : 88;
    const left = Math.min(Math.max(8, rect.left), Math.max(8, window.innerWidth - width - 8));
    const top =
      rect.bottom + estimatedHeight + 8 <= window.innerHeight
        ? rect.bottom + 8
        : Math.max(8, rect.top - estimatedHeight - 8);
    setPosition({ left, top, container: anchor.closest('dialog') ?? document.body });
  };

  const label = manual
    ? t('match_tooltip.manual')
    : tier === 'no_match' && score === 0
      ? t('confidence.no_match')
      : t('confidence_value', { value: score, label: t(`confidence.${tier}`) });
  const showMethod = !manual && method !== 'no_name_match';

  return (
    <div className="mt-1.5 flex min-w-0 items-center">
      <button
        ref={anchorRef}
        type="button"
        className="inline-flex min-w-0 cursor-help items-center gap-1.5 text-left text-[11px] leading-4"
        onMouseEnter={show}
        onMouseLeave={() => setPosition(null)}
        onFocus={show}
        onBlur={() => setPosition(null)}
      >
        {categoryWarning ? (
          <AlertTriangle size={12} className="shrink-0 text-warning" aria-hidden="true" />
        ) : (
          <span
            className={`h-2 w-2 shrink-0 rounded-full ${
              manual ? 'bg-primary' : confidenceDotClass(tier)
            }`}
            aria-hidden="true"
          />
        )}
        <span
          className={`shrink-0 font-medium ${manual ? 'text-primary' : confidenceTextClass(tier)}`}
        >
          {label}
        </span>
        {showMethod && (
          <span className="truncate text-base-content/50">· {t(`match_methods.${method}`)}</span>
        )}
      </button>

      {position &&
        createPortal(
          <aside
            role="tooltip"
            className="pointer-events-none fixed z-[1100] w-64 rounded-lg border border-base-300 bg-base-100 p-3 text-left text-xs font-normal text-base-content shadow-xl"
            style={{ left: position.left, top: position.top }}
          >
            <p className="font-semibold text-base-content">{destinationName}</p>
            {manual ? (
              <p className="mt-1 text-primary">{t('match_tooltip.manual')}</p>
            ) : categoryWarning ? (
              <p className="mt-1 text-warning">{t('match_tooltip.category_warning')}</p>
            ) : (
              <p className="mt-1 text-base-content/70">{t(`match_methods.${method}`)}</p>
            )}
          </aside>,
          position.container,
        )}
    </div>
  );
}
