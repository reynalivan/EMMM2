import {
  AlertCircle,
  AlertTriangle,
  CheckCircle2,
  ChevronRight,
  Loader2,
  MinusCircle,
} from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';

export type ChecklistRowStatus = 'idle' | 'ok' | 'warn' | 'error' | 'ignored';
export type SummaryTone = 'primary' | 'success' | 'error' | 'warning' | 'neutral';

export function StatusChecklistIcon({
  status,
  loading,
}: {
  status: ChecklistRowStatus;
  loading?: boolean;
}) {
  if (loading) {
    return (
      <Loader2
        size={18}
        className="shrink-0 animate-spin text-info motion-reduce:animate-none"
        aria-hidden="true"
      />
    );
  }
  if (status === 'ok' || status === 'ignored') {
    return <CheckCircle2 size={18} className="shrink-0 text-success" aria-hidden="true" />;
  }
  if (status === 'warn') {
    return <AlertTriangle size={18} className="shrink-0 text-warning" aria-hidden="true" />;
  }
  if (status === 'error') {
    return <AlertCircle size={18} className="shrink-0 text-error" aria-hidden="true" />;
  }
  return <MinusCircle size={18} className="shrink-0 text-base-content/40" aria-hidden="true" />;
}

export interface StatusChecklistRowProps {
  status: ChecklistRowStatus;
  loading: boolean;
  title: string;
  detail: string;
  badge?: string;
  checkingLabel?: string;
  safeLabel?: string;
  ignoredLabel?: string;
  failedLabel?: string;
  actionLabel: string;
  actionDisabled?: boolean;
  allowWarnClick?: boolean;
  onAction: () => void;
  onRowClick?: () => void;
}

export function StatusChecklistRow({
  status,
  loading,
  title,
  detail,
  badge,
  checkingLabel,
  safeLabel,
  ignoredLabel,
  failedLabel,
  actionLabel,
  actionDisabled,
  allowWarnClick = true,
  onAction,
  onRowClick,
}: StatusChecklistRowProps) {
  const { t } = useTranslation(['scanner', 'common']);
  const isResolved = status === 'ok' || status === 'ignored';
  const clickable =
    !loading && Boolean(onRowClick) && (isResolved || (allowWarnClick && status === 'warn'));

  return (
    <div
      role={clickable ? 'button' : undefined}
      tabIndex={clickable ? 0 : undefined}
      onClick={clickable ? onRowClick : undefined}
      onKeyDown={
        clickable
          ? (event) => {
              if (event.key === 'Enter' || event.key === ' ') {
                event.preventDefault();
                onRowClick?.();
              }
            }
          : undefined
      }
      className={`group flex flex-col gap-2.5 px-4 py-3.5 transition-colors duration-150 ease-out sm:flex-row sm:items-center sm:justify-between sm:gap-3 ${
        loading
          ? 'bg-info/[0.04]'
          : clickable
            ? 'cursor-pointer hover:bg-base-content/[0.04] focus-visible:outline focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-primary'
            : ''
      }`}
    >
      <div className="flex min-w-0 flex-1 items-start gap-3 sm:items-center">
        <span className="mt-0.5 shrink-0 sm:mt-0">
          <StatusChecklistIcon status={status} loading={loading} />
        </span>
        <div className="min-w-0 flex-1">
          <p className="text-sm font-medium text-base-content sm:truncate">{title}</p>
          <p className="line-clamp-2 text-xs text-base-content/65 sm:truncate">{detail}</p>
        </div>
      </div>

      <div className="flex shrink-0 flex-wrap items-center gap-2 pl-7 sm:flex-nowrap sm:justify-end sm:gap-2.5 sm:pl-0">
        {loading ? (
          <span className="badge badge-info badge-soft badge-sm min-w-20 justify-center gap-1.5 font-medium">
            {checkingLabel ?? t('scanner:optimizer.checklist.checking', 'Checking...')}
          </span>
        ) : isResolved ? (
          <div className="flex items-center gap-1.5">
            <span className="badge badge-success badge-soft badge-sm min-w-20 justify-center font-medium">
              {status === 'ignored'
                ? (ignoredLabel ?? t('common:safety_filter.ignored', 'Ignored'))
                : (safeLabel ?? t('common:safety_filter.safe', 'Safe'))}
            </span>
            {clickable && (
              <ChevronRight
                size={15}
                className="text-base-content/40 transition-transform group-hover:translate-x-0.5 group-hover:text-base-content/70"
                aria-hidden="true"
              />
            )}
          </div>
        ) : (
          <>
            {badge && (
              <span
                className={`badge badge-sm font-medium tabular-nums ${
                  status === 'error' ? 'badge-error badge-soft' : 'badge-warning badge-soft'
                }`}
              >
                {badge}
              </span>
            )}
            {status === 'error' && failedLabel && (
              <span className="badge badge-error badge-soft badge-sm font-medium">
                {failedLabel}
              </span>
            )}
            <button
              type="button"
              className={`btn btn-xs min-w-20 transition-[transform,background-color,border-color,color] duration-150 ease-out active:scale-[0.98] motion-reduce:transform-none sm:btn-sm sm:min-w-24 ${
                status === 'error' && failedLabel
                  ? 'btn-error btn-outline'
                  : status === 'warn' || !failedLabel
                    ? 'btn-outline'
                    : 'btn-ghost text-base-content/75'
              }`}
              disabled={actionDisabled}
              onClick={(event) => {
                event.stopPropagation();
                onAction();
              }}
            >
              {actionLabel}
            </button>
          </>
        )}
      </div>
    </div>
  );
}

const SUMMARY_TONE_CLASSES: Record<SummaryTone, { value: string; border: string }> = {
  error: { value: 'text-error', border: 'border-error/25 bg-error/[0.05]' },
  warning: { value: 'text-warning', border: 'border-warning/25 bg-warning/[0.05]' },
  success: { value: 'text-success', border: 'border-success/25 bg-success/[0.05]' },
  primary: { value: 'text-base-content', border: 'border-base-content/10 bg-base-200/40' },
  neutral: { value: 'text-base-content/60', border: 'border-base-content/10 bg-base-200/40' },
};

export function ChecklistSummaryCard({
  label,
  value,
  tone,
}: {
  label: string;
  value: number;
  tone: SummaryTone;
}) {
  const cls = SUMMARY_TONE_CLASSES[tone];
  return (
    <div className={`rounded-xl border px-4 py-3 ${cls.border}`}>
      <p className="text-[11px] font-medium text-base-content/60">{label}</p>
      <p className={`mt-0.5 text-2xl font-semibold tabular-nums ${cls.value}`}>{value}</p>
    </div>
  );
}

export function ChecklistGroup({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="space-y-2 pt-1">
      <h2 className="px-1 text-xs font-medium text-base-content/65">{title}</h2>
      <div className="divide-y divide-base-content/10 overflow-hidden rounded-xl border border-base-content/10 bg-base-200/30">
        {children}
      </div>
    </section>
  );
}
