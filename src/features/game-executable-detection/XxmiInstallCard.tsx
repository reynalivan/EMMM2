import { useEffect, useRef, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import { open } from '@tauri-apps/plugin-dialog';
import { CheckCircle2, Download, FolderOpen, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';

interface XxmiInstallCardProps {
  onInstalled: (launcherExePath: string) => void;
  className?: string;
}

interface ProgressPayload {
  stage: string;
  percent: number;
  message: string;
}

function isCancelledError(err: unknown): boolean {
  if (typeof err === 'string') return err.toLowerCase().includes('cancel');
  if (err && typeof err === 'object') {
    const record = err as Record<string, unknown>;
    if (record.type === 'Cancelled') return true;
    const msg = formatAppError(err).toLowerCase();
    return msg.includes('cancelled') || msg.includes('canceled');
  }
  return false;
}

export function XxmiInstallCard({ onInstalled, className = '' }: XxmiInstallCardProps) {
  const { t } = useTranslation(['settings', 'common']);
  const [destination, setDestination] = useState('');
  const [installing, setInstalling] = useState(false);
  const installingRef = useRef(false);
  const mountedRef = useRef(true);
  const [progress, setProgress] = useState<ProgressPayload | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [cancelledNotice, setCancelledNotice] = useState(false);
  const [verifiedInfo, setVerifiedInfo] = useState<{
    version: string | null;
    sha256: boolean;
  } | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    installingRef.current = installing;
  }, [installing]);

  useEffect(() => {
    return () => {
      if (installingRef.current) {
        void commands.cancelXxmiInstall().catch(() => {
          // Best-effort cancellation on unmount.
        });
      }
    };
  }, []);

  useEffect(() => {
    void commands
      .getDefaultXxmiInstallDir()
      .then((res) => {
        if (mountedRef.current && res.path) setDestination((prev) => prev || res.path || '');
      })
      .catch(() => {
        // Fallback: user picks destination manually.
      });
  }, []);

  useEffect(() => {
    if (!installing) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void listen<ProgressPayload>('xxmi:install-progress', (event) => {
      if (!disposed && mountedRef.current) setProgress(event.payload);
    })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch((err) => {
        if (!disposed && mountedRef.current) setError(formatAppError(err));
      });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [installing]);

  const handleBrowse = async () => {
    try {
      const selected = await open({ directory: true, multiple: false });
      if (mountedRef.current && typeof selected === 'string' && selected.trim()) {
        setDestination(selected);
        setError(null);
        setCancelledNotice(false);
      }
    } catch (err) {
      if (mountedRef.current) setError(formatAppError(err));
    }
  };

  const handleInstall = async () => {
    setInstalling(true);
    setError(null);
    setCancelledNotice(false);
    setVerifiedInfo(null);
    setProgress({ stage: 'resolving', percent: 2, message: t('settings:xxmi_setup.starting') });
    try {
      const result = await commands.installPortableXxmiCmd(destination.trim() || null);
      if (!mountedRef.current) return;
      setVerifiedInfo({ version: result.version, sha256: result.sha256_verified });
      onInstalled(result.launcher_exe);
    } catch (err) {
      if (!mountedRef.current) return;
      if (isCancelledError(err)) {
        setCancelledNotice(true);
      } else {
        setError(formatAppError(err));
      }
    } finally {
      if (mountedRef.current) setInstalling(false);
    }
  };

  const handleCancel = () => {
    void commands.cancelXxmiInstall().catch((err) => {
      if (mountedRef.current) setError(formatAppError(err));
    });
  };

  return (
    <div
      className={`rounded-xl border border-base-content/10 bg-base-200/70 p-3 text-xs space-y-2 ${className}`}
    >
      <div className="flex items-start justify-between gap-2">
        <div>
          <p className="font-semibold text-base-content">{t('settings:xxmi_setup.title')}</p>
          <p className="text-[11px] text-base-content/65">{t('settings:xxmi_setup.description')}</p>
        </div>
        {verifiedInfo && (
          <span className="badge badge-success badge-xs gap-1 shrink-0">
            <CheckCircle2 size={10} />
            {verifiedInfo.version ?? 'OK'}
          </span>
        )}
      </div>

      <div className="join w-full">
        <input
          type="text"
          value={destination}
          onChange={(e) => setDestination(e.target.value)}
          placeholder={t('settings:xxmi_setup.destination_placeholder')}
          disabled={installing}
          className="input input-bordered input-xs join-item flex-1 font-mono"
        />
        <button
          type="button"
          className="btn btn-neutral btn-xs join-item"
          disabled={installing}
          onClick={() => void handleBrowse()}
          aria-label={t('common:actions.browse')}
        >
          <FolderOpen size={12} />
        </button>
      </div>

      {installing && progress && (
        <div className="space-y-1">
          <progress
            className="progress progress-primary h-1.5 w-full"
            value={progress.percent}
            max={100}
          />
          <p className="text-[11px] text-base-content/70 font-mono truncate">
            {t('settings:xxmi_setup.progress_label', {
              percent: progress.percent,
              message: progress.message,
            })}
          </p>
        </div>
      )}

      {cancelledNotice && (
        <p className="text-[11px] text-base-content/70">{t('settings:xxmi_setup.cancelled')}</p>
      )}

      {error && <p className="text-[11px] text-error">{error}</p>}

      {verifiedInfo && !verifiedInfo.sha256 && (
        <p className="text-[11px] text-warning">{t('settings:xxmi_setup.no_checksum_warning')}</p>
      )}

      <div className="flex items-center justify-end gap-2">
        {installing ? (
          <button type="button" className="btn btn-ghost btn-xs gap-1" onClick={handleCancel}>
            <X size={12} />
            {t('common:actions.cancel')}
          </button>
        ) : (
          <button
            type="button"
            className="btn btn-primary btn-xs gap-1.5"
            onClick={() => void handleInstall()}
          >
            <Download size={12} />
            {t('settings:xxmi_setup.install_btn')}
          </button>
        )}
      </div>
    </div>
  );
}
