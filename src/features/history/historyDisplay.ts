import type { ActionHistoryStep } from '@/shared/api/tauri/bindings';

export type DayGroupKey = 'today' | 'yesterday' | 'earlier';

/** Parses SQLite UTC timestamps (`YYYY-MM-DD HH:MM:SS`) and ISO-8601 strings safely. */
export function parseHistoryDate(raw: string): Date | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  const normalized =
    /^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}/.test(trimmed) && !trimmed.endsWith('Z')
      ? `${trimmed.replace(' ', 'T')}Z`
      : trimmed;
  const date = new Date(normalized);
  return Number.isNaN(date.getTime()) ? null : date;
}

export function getDayGroupKey(raw: string, now = new Date()): DayGroupKey {
  const date = parseHistoryDate(raw);
  if (!date) return 'earlier';
  const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const startOfDate = new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
  const diffDays = Math.round((startOfToday - startOfDate) / 86_400_000);
  if (diffDays <= 0) return 'today';
  if (diffDays === 1) return 'yesterday';
  return 'earlier';
}

export function formatRelativeTime(raw: string, locale?: string, now = new Date()): string {
  const date = parseHistoryDate(raw);
  if (!date) return raw;
  const diffSec = Math.round((date.getTime() - now.getTime()) / 1000);
  const absSec = Math.abs(diffSec);
  const rtf = new Intl.RelativeTimeFormat(locale || undefined, { numeric: 'auto' });

  if (absSec < 45) return rtf.format(0, 'second');
  if (absSec < 3600) return rtf.format(Math.round(diffSec / 60), 'minute');
  if (absSec < 86_400) return rtf.format(Math.round(diffSec / 3600), 'hour');
  if (absSec < 7 * 86_400) return rtf.format(Math.round(diffSec / 86_400), 'day');

  return new Intl.DateTimeFormat(locale || undefined, {
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  }).format(date);
}

/** Returns the folder/file basename while keeping full path available for tooltips. */
export function shortPathLabel(rawPath: string | null | undefined): string {
  if (!rawPath) return '';
  const cleaned = rawPath.replace(/[\\/]+$/, '');
  const parts = cleaned.split(/[\\/]/);
  return parts[parts.length - 1] || rawPath;
}

export function formatStepSummary(step: ActionHistoryStep): { text: string; title: string } {
  const oldShort = shortPathLabel(step.old_path);
  const newShort = shortPathLabel(step.new_path);
  if (oldShort && newShort && oldShort !== newShort) {
    return {
      text: `${oldShort} → ${newShort}`,
      title: `${step.old_path ?? ''} → ${step.new_path ?? ''}`,
    };
  }
  const single = newShort || oldShort;
  const singleFull = step.new_path || step.old_path || '';
  return { text: single, title: singleFull };
}

export function defaultRestorePointLabel(locale?: string, now = new Date()): string {
  return new Intl.DateTimeFormat(locale || undefined, {
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  }).format(now);
}
