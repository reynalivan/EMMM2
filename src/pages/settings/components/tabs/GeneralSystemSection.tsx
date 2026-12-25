import { AlertTriangle, CheckCircle, Download, RefreshCw, ShieldCheck } from 'lucide-react';
import { getVersion } from '@tauri-apps/api/app';
import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import type { AppSettings, IntegrityVerificationResult } from '@/shared/api/tauri/bindings.gen';
import { formatBytes } from '@/shared/lib/utils/formatters';
import { useAppUpdater } from '../../hooks/useAppUpdater';
import { TrustInformationDialog, type TrustDocument } from '../TrustInformationDialog';
import { SettingsRow, SettingsSection } from '../SettingsLayout';

interface GeneralSystemSectionProps {
  settings: AppSettings | undefined;
  telemetryPending: boolean;
  onToggleTelemetry: (enabled: boolean) => void;
}

export function GeneralSystemSection({
  settings,
  telemetryPending,
  onToggleTelemetry,
}: GeneralSystemSectionProps) {
  const { t } = useTranslation(['settings', 'common']);
  const [appVersion, setAppVersion] = useState('');
  const [activeTrustDocument, setActiveTrustDocument] = useState<TrustDocument | null>(null);
  const [isVerifyingIntegrity, setIsVerifyingIntegrity] = useState(false);
  const [integrityResult, setIntegrityResult] = useState<IntegrityVerificationResult | null>(null);
  const [integrityError, setIntegrityError] = useState<string | null>(null);

  const handleVerifyIntegrity = async () => {
    setIsVerifyingIntegrity(true);
    setIntegrityError(null);
    try {
      const result = await commands.verifyAppIntegrity();
      setIntegrityResult(result);
    } catch (err) {
      setIntegrityResult(null);
      setIntegrityError(err instanceof Error ? err.message : String(err));
    } finally {
      setIsVerifyingIntegrity(false);
    }
  };
  const {
    update,
    isChecking,
    isInstalling,
    progress,
    error: updateError,
    hasChecked,
    checkForUpdate,
    downloadAndInstall,
    dismiss,
  } = useAppUpdater();

  useEffect(() => {
    getVersion()
      .then(setAppVersion)
      .catch(() => setAppVersion(t('common:status.not_set')));
  }, [t]);

  const progressPercent =
    progress && progress.total
      ? Math.min(100, Math.round((progress.downloaded / progress.total) * 100))
      : null;

  return (
    <>
      <SettingsSection id="system-heading" title={t('general.system.title')}>
        <SettingsRow
          label={t('general.diagnostics.title')}
          description={t('general.diagnostics.description')}
          control={
            <label className="label cursor-pointer gap-2 py-0" htmlFor="anonymous-diagnostics">
              <span className="label-text text-xs">{t('general.diagnostics.toggle')}</span>
              <input
                id="anonymous-diagnostics"
                type="checkbox"
                className="toggle toggle-sm toggle-primary"
                checked={settings?.diagnostics?.telemetry_enabled ?? false}
                disabled={telemetryPending || !settings}
                onChange={(event) => onToggleTelemetry(event.target.checked)}
              />
            </label>
          }
        />
        <div className="divide-y divide-base-300/70 border-t border-base-300/70">
          {(['privacy', 'terms', 'credits'] as const).map((document) => (
            <button
              key={document}
              type="button"
              className="flex w-full items-center justify-between gap-4 py-3 text-left text-sm transition-colors duration-150 hover:text-primary focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-primary"
              onClick={() => setActiveTrustDocument(document)}
            >
              <span>
                <span className="block font-medium">
                  {t(`general.trust.${document}.card_title`)}
                </span>
                <span className="mt-0.5 block text-xs text-base-content/60">
                  {t(`general.trust.${document}.card_desc`)}
                </span>
              </span>
              <span aria-hidden="true">›</span>
            </button>
          ))}
        </div>
        <div className="border-t border-base-300/70 py-4">
          <div className="flex flex-wrap items-start justify-between gap-3">
            <div>
              <p className="text-sm font-medium">{t('update.title')}</p>
              <p className="mt-0.5 text-xs text-base-content/60">
                {t('update.current_version', {
                  version: appVersion || t('common:status.not_set'),
                })}
              </p>
            </div>
            <button
              type="button"
              className="btn btn-outline btn-sm gap-2"
              onClick={() => void checkForUpdate()}
              disabled={isChecking || isInstalling}
            >
              <RefreshCw size={15} className={isChecking ? 'animate-spin' : ''} />
              {isChecking ? t('update.checking') : t('update.check_btn')}
            </button>
          </div>

          {update && (
            <div className="mt-3 rounded-md border border-info/25 bg-info/10 p-3 text-sm">
              <div className="flex gap-2">
                <Download size={17} className="mt-0.5 shrink-0 text-info" />
                <div className="min-w-0 flex-1">
                  <p className="font-medium">
                    {t('update.available', { version: update.version })}
                  </p>
                  {update.body && (
                    <p className="mt-1 line-clamp-2 whitespace-pre-wrap text-xs text-base-content/65">
                      {update.body}
                    </p>
                  )}
                </div>
              </div>
              {!isInstalling && (
                <>
                  {update.canSelfUpdate === false && (
                    <div
                      className="mt-3 flex items-start gap-2 rounded-md border border-warning/35 bg-warning/10 p-2.5 text-xs text-warning-content"
                      role="alert"
                    >
                      <AlertTriangle size={14} className="mt-0.5 shrink-0 text-warning" />
                      <div className="min-w-0 flex-1">
                        <p className="font-medium">{t('update.not_writable_title')}</p>
                        <p className="mt-0.5 text-base-content/75">
                          {update.manualUpdateReason ??
                            t('update.not_writable_desc', { dir: update.installDir })}
                        </p>
                      </div>
                    </div>
                  )}
                  <div className="mt-3 flex justify-end">
                    <button
                      type="button"
                      className="btn btn-primary btn-sm gap-2"
                      disabled={update.canSelfUpdate === false}
                      onClick={() => void downloadAndInstall()}
                    >
                      <Download size={15} />
                      {t('update.install_btn')}
                    </button>
                  </div>
                </>
              )}
            </div>
          )}

          {progress && (
            <div className="mt-3" role="status">
              <div className="mb-1 flex justify-between gap-3 text-xs text-base-content/70">
                <span>
                  {t('update.downloading', {
                    downloaded: formatBytes(progress.downloaded),
                    total: progress.total ? formatBytes(progress.total) : '?',
                  })}
                </span>
                {progressPercent !== null && <span>{progressPercent}%</span>}
              </div>
              <progress
                className="progress progress-primary w-full"
                value={progressPercent ?? undefined}
                max={100}
              />
            </div>
          )}

          {updateError && (
            <div
              className="mt-3 flex items-center gap-2 rounded-md border border-error/25 bg-error/10 p-3 text-sm text-error"
              role="alert"
            >
              <AlertTriangle size={17} className="shrink-0" />
              <span className="min-w-0 flex-1">{updateError}</span>
              <button type="button" className="btn btn-ghost btn-xs" onClick={dismiss}>
                {t('common:action.dismiss')}
              </button>
            </div>
          )}

          {hasChecked && !update && !isChecking && !updateError && !progress && (
            <p className="mt-3 flex items-center gap-2 text-xs text-success" role="status">
              <CheckCircle size={16} />
              {t('update.latest')}
            </p>
          )}

          <div className="mt-4 border-t border-base-300/70 pt-3">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div>
                <p className="text-sm font-medium">{t('general.integrity.title')}</p>
                <p className="mt-0.5 text-xs text-base-content/60">
                  {t('general.integrity.description')}
                </p>
              </div>
              <button
                type="button"
                className="btn btn-outline btn-sm gap-2"
                onClick={() => void handleVerifyIntegrity()}
                disabled={isVerifyingIntegrity}
              >
                <ShieldCheck size={15} className={isVerifyingIntegrity ? 'animate-pulse' : ''} />
                {isVerifyingIntegrity
                  ? t('general.integrity.checking')
                  : t('general.integrity.check_btn')}
              </button>
            </div>
            {integrityError && (
              <div
                className="mt-2 rounded-md border border-error/25 bg-error/10 p-2.5 text-xs text-error"
                role="alert"
              >
                {integrityError}
              </div>
            )}
            {integrityResult && (
              <div
                className={`mt-2 rounded-md border p-2.5 text-xs ${
                  integrityResult.manifestFound && integrityResult.issues.length === 0
                    ? 'border-success/25 bg-success/10 text-success'
                    : 'border-warning/35 bg-warning/10 text-base-content'
                }`}
                role={
                  integrityResult.manifestFound && integrityResult.issues.length === 0
                    ? 'status'
                    : 'alert'
                }
              >
                <p className="font-medium">
                  {!integrityResult.manifestFound
                    ? t('general.integrity.unavailable')
                    : integrityResult.issues.length === 0
                      ? t('general.integrity.ok')
                      : t('general.integrity.issues')}
                </p>
                {integrityResult.manifestFound && integrityResult.issues.length > 0 && (
                  <ul className="mt-1 list-disc space-y-0.5 pl-4 text-base-content/75">
                    {integrityResult.issues.slice(0, 3).map((issue) => (
                      <li key={issue}>{issue}</li>
                    ))}
                  </ul>
                )}
              </div>
            )}
          </div>
        </div>
      </SettingsSection>
      <TrustInformationDialog
        document={activeTrustDocument}
        onClose={() => setActiveTrustDocument(null)}
      />
    </>
  );
}
