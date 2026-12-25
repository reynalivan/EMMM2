import type { TFunction } from 'i18next';
import { formatAppError } from '@/shared/lib/appError';

export function formatDiscoverError(error: unknown, t: TFunction<'discover'>): string {
  const formatted = formatAppError(error);
  const raw =
    formatted !== 'Unexpected error'
      ? formatted
      : error instanceof Error
        ? error.message
        : typeof error === 'string'
          ? error
          : '';
  if (/md5_mismatch/i.test(raw)) return t('errors.md5_mismatch');
  if (/429|rate-limited|rate limit/i.test(raw)) return t('errors.rate_limited');
  if (/\bhttp\s*5\d{2}\b|server unavailable|maintenance|html response/i.test(raw)) {
    return t('errors.server_down');
  }
  if (/404|not found|410/i.test(raw)) return t('errors.not_found');
  if (/401|403|forbidden|access denied/i.test(raw)) return t('errors.access_denied');
  if (/timed out|timeout/i.test(raw)) return t('errors.timeout');
  if (/offline|connect|dns|network|failed to send|error sending request/i.test(raw)) {
    return t('errors.offline');
  }
  return raw || t('errors.offline');
}
