import { ArrowLeft, Globe, KeyRound, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';

interface BrowserReturnBannerProps {
  reason?: string;
  onReturn: () => void;
  onDismiss?: () => void;
}

export function BrowserReturnBanner({ reason, onReturn, onDismiss }: BrowserReturnBannerProps) {
  const { t } = useTranslation(['browser']);

  return (
    <div
      role="region"
      aria-label={t('return_banner.back_to_discover')}
      className="relative z-10 flex min-h-10 shrink-0 items-center justify-between gap-3 border-b border-primary/20 bg-primary/10 px-3 py-1.5"
    >
      <div className="flex min-w-0 items-center gap-2 text-xs text-base-content">
        {reason === 'gb-auth' ? (
          <KeyRound className="h-3.5 w-3.5 shrink-0 text-primary" aria-hidden="true" />
        ) : (
          <Globe className="h-3.5 w-3.5 shrink-0 text-primary" aria-hidden="true" />
        )}
        <span className="truncate font-medium">
          {reason === 'gb-auth'
            ? t('return_banner.gb_auth_hint')
            : t('return_banner.mod_page_hint')}
        </span>
      </div>
      <div className="flex shrink-0 items-center gap-1.5">
        <button type="button" onClick={onReturn} className="btn btn-primary btn-xs gap-1.5">
          <ArrowLeft className="h-3.5 w-3.5" aria-hidden="true" />
          <span>{t('return_banner.back_to_discover')}</span>
        </button>
        {onDismiss && (
          <button
            type="button"
            aria-label={t('return_banner.dismiss')}
            title={t('return_banner.dismiss')}
            onClick={onDismiss}
            className="btn btn-ghost btn-xs btn-square text-base-content/60 hover:text-base-content"
          >
            <X className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        )}
      </div>
    </div>
  );
}
