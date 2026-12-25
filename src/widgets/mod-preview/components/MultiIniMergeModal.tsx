import { useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import {
  AlertTriangle,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  GitMerge,
  Loader2,
  X,
} from 'lucide-react';
import { commands, type MultiIniMergePreviewDto } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { useToastStore } from '@/shared/ui/toast';

interface MultiIniMergeModalProps {
  open: boolean;
  gameId: string;
  relativeModFolder: string;
  onClose: () => void;
  onApplied?: () => void;
}

const FRIENDLY_CHECK_LABELS: Record<string, string> = {
  V4: 'All actions stay connected',
  V5: 'Asset paths remain valid',
  V6: 'No new broken links',
  V7: 'No unrecognized lines',
  V9: 'No ambiguous section conflicts',
  V10: 'No conflicting temporary variables',
  V11: 'No duplicate file includes',
};

function buildSummaryText(
  preview: MultiIniMergePreviewDto,
  t: (key: string, opts?: Record<string, unknown>) => string,
): string {
  const parts: string[] = [t('ini_merge.files_ready', { count: preview.stats.file_count })];
  const autoFixes = preview.stats.section_collisions + preview.stats.variable_collisions;
  if (autoFixes > 0) {
    parts.push(t('ini_merge.conflicts_resolved', { count: autoFixes }));
  }
  const pathUpdates = preview.stats.rewritten_paths + preview.stats.rewritten_refs;
  if (pathUpdates > 0) {
    parts.push(t('ini_merge.links_updated', { count: pathUpdates }));
  }
  return parts.join(' · ');
}

export function MultiIniMergeModal({
  open,
  gameId,
  relativeModFolder,
  onClose,
  onApplied,
}: MultiIniMergeModalProps) {
  const { t } = useTranslation(['preview']);
  const pushToast = useToastStore((s) => s.addToast);
  const [outputName, setOutputName] = useState('merged.ini');
  const [optionsOpen, setOptionsOpen] = useState(false);
  const [changesOpen, setChangesOpen] = useState(false);
  const [isLoading, setIsLoading] = useState(false);
  const [isApplying, setIsApplying] = useState(false);
  const [preview, setPreview] = useState<MultiIniMergePreviewDto | null>(null);
  const [error, setError] = useState<string | null>(null);
  const checkSeqRef = useRef(0);
  const applyingRef = useRef(false);

  const runCheck = useCallback(
    async (targetName: string) => {
      const seq = ++checkSeqRef.current;
      setIsLoading(true);
      setError(null);
      try {
        const data = await commands.previewMultiIniMerge(
          gameId,
          relativeModFolder,
          targetName.trim() || null,
        );
        if (seq !== checkSeqRef.current) return;
        setPreview(data);
      } catch (err) {
        if (seq !== checkSeqRef.current) return;
        setPreview(null);
        setError(formatAppError(err));
      } finally {
        if (seq === checkSeqRef.current) {
          setIsLoading(false);
        }
      }
    },
    [gameId, relativeModFolder],
  );

  useEffect(() => {
    if (!open) return;
    setOutputName('merged.ini');
    setOptionsOpen(false);
    setChangesOpen(false);
    void runCheck('merged.ini');
    return () => {
      checkSeqRef.current += 1;
    };
  }, [open, runCheck]);

  if (!open) return null;

  const failedChecks = preview?.invariants.filter((inv) => !inv.ok) ?? [];

  const handleApply = async () => {
    if (!preview || !preview.can_apply || applyingRef.current) return;
    applyingRef.current = true;
    setIsApplying(true);
    setError(null);
    try {
      const data = await commands.applyMultiIniMerge(
        gameId,
        relativeModFolder,
        outputName.trim() || null,
        true,
      );
      pushToast(
        'success',
        `Combined ${data.stats.file_count} files into ${preview.output_name}. Originals backed up.`,
      );
      onApplied?.();
      onClose();
    } catch (err) {
      setError(formatAppError(err));
    } finally {
      applyingRef.current = false;
      setIsApplying(false);
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-base-300/70 p-4 backdrop-blur-xs"
      role="dialog"
      aria-modal="true"
      aria-labelledby="multi-ini-merge-title"
    >
      <div className="w-full max-w-lg rounded-box border border-base-300 bg-base-100 p-5 shadow-xl">
        <div className="flex items-start justify-between gap-3">
          <div>
            <h2
              id="multi-ini-merge-title"
              className="flex items-center gap-2 text-base font-semibold"
            >
              <GitMerge className="h-4 w-4 text-primary" />
              {t('ini_merge.title', 'Combine INI Files')}
            </h2>
            <p className="mt-1 text-xs text-base-content/70">
              {t(
                'ini_merge.desc',
                "Combines this mod's active config files into one clean file. Originals are backed up automatically.",
              )}
            </p>
          </div>
          <button
            type="button"
            className="btn btn-ghost btn-sm btn-square"
            aria-label={t('ini_merge.close', 'Close')}
            onClick={onClose}
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="mt-4 space-y-3">
          {isLoading && (
            <div className="flex items-center gap-2 rounded-field border border-base-300 bg-base-200/40 px-3 py-3 text-xs text-base-content/70">
              <Loader2 className="h-4 w-4 animate-spin text-primary" />
              {t('ini_merge.checking', 'Checking files for conflicts...')}
            </div>
          )}

          {error && (
            <div className="alert alert-error py-2.5 text-xs">
              <span>{error}</span>
            </div>
          )}

          {!isLoading && preview && failedChecks.length === 0 && (
            <div className="flex items-start gap-2.5 rounded-field border border-success/30 bg-success/10 px-3 py-2.5 text-xs">
              <CheckCircle2 className="mt-0.5 h-4 w-4 shrink-0 text-success" />
              <div>
                <div className="font-semibold text-base-content">
                  {t('ini_merge.safe', 'Safe to combine')}
                </div>
                <div className="mt-0.5 text-base-content/75">{buildSummaryText(preview, t)}</div>
              </div>
            </div>
          )}

          {!isLoading && preview && failedChecks.length > 0 && (
            <div className="space-y-2 rounded-field border border-warning/40 bg-warning/10 p-3 text-xs">
              <div className="flex items-center gap-2 font-semibold text-base-content">
                <AlertTriangle className="h-4 w-4 shrink-0 text-warning" />
                {t('ini_merge.blocked', "Can't combine automatically yet")}
              </div>
              <ul className="space-y-1 pl-6 text-base-content/80">
                {failedChecks.map((inv) => (
                  <li key={inv.code} className="list-disc">
                    <span className="font-medium">
                      {t(`ini_merge.checks.${inv.code}`, {
                        defaultValue: FRIENDLY_CHECK_LABELS[inv.code] ?? inv.label,
                      })}
                      :
                    </span>{' '}
                    {inv.detail}
                  </li>
                ))}
              </ul>
            </div>
          )}

          {!isLoading && preview && preview.sample_notes.length > 0 && (
            <div className="rounded-field border border-base-300">
              <button
                type="button"
                className="flex w-full items-center justify-between px-3 py-2 text-left text-xs font-medium text-base-content/80 hover:bg-base-200/50"
                onClick={() => setChangesOpen((v) => !v)}
              >
                <span>{t('ini_merge.view_changes', { count: preview.sample_notes.length })}</span>
                {changesOpen ? (
                  <ChevronDown className="h-3.5 w-3.5" />
                ) : (
                  <ChevronRight className="h-3.5 w-3.5" />
                )}
              </button>
              {changesOpen && (
                <pre className="max-h-36 overflow-auto border-t border-base-300 bg-base-200/60 p-2.5 font-mono text-[11px] leading-relaxed">
                  {preview.sample_notes.join('\n')}
                </pre>
              )}
            </div>
          )}

          <div className="rounded-field border border-base-300">
            <button
              type="button"
              className="flex w-full items-center justify-between px-3 py-2 text-left text-xs font-medium text-base-content/70 hover:bg-base-200/50"
              onClick={() => setOptionsOpen((v) => !v)}
            >
              <span>{t('ini_merge.options', 'Options')}</span>
              {optionsOpen ? (
                <ChevronDown className="h-3.5 w-3.5" />
              ) : (
                <ChevronRight className="h-3.5 w-3.5" />
              )}
            </button>
            {optionsOpen && (
              <div className="flex items-end gap-2 border-t border-base-300 p-3">
                <label className="form-control flex-1">
                  <span className="label-text mb-1 text-xs text-base-content/70">
                    {t('ini_merge.output_filename', 'Output filename')}
                  </span>
                  <input
                    type="text"
                    className="input input-bordered input-sm font-mono"
                    value={outputName}
                    onChange={(e) => setOutputName(e.target.value)}
                    placeholder="merged.ini"
                  />
                </label>
                <button
                  type="button"
                  className="btn btn-outline btn-sm"
                  onClick={() => void runCheck(outputName)}
                  disabled={isLoading || isApplying}
                >
                  {t('ini_merge.recheck', 'Recheck')}
                </button>
              </div>
            )}
          </div>
        </div>

        <div className="mt-5 flex justify-end gap-2">
          <button type="button" className="btn btn-ghost btn-sm" onClick={onClose}>
            {t('ini_merge.cancel', 'Cancel')}
          </button>
          <button
            type="button"
            className="btn btn-primary btn-sm"
            disabled={isLoading || !preview || !preview.can_apply || isApplying}
            onClick={handleApply}
          >
            {isApplying && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
            {t('ini_merge.combine', 'Combine Files')}
          </button>
        </div>
      </div>
    </div>
  );
}
