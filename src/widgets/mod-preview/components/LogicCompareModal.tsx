import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ChevronDown, ChevronRight, Columns2, X } from 'lucide-react';

export interface LogicCompareEntry {
  title: string;
  originalIni: string;
  generatedIni: string;
}

interface LogicCompareModalProps {
  open: boolean;
  entries: LogicCompareEntry[];
  onClose: () => void;
}

export function LogicCompareModal({ open, entries, onClose }: LogicCompareModalProps) {
  const { t } = useTranslation(['preview']);
  const [showCode, setShowCode] = useState(false);

  if (!open) return null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-base-300/70 p-4 backdrop-blur-xs"
      role="dialog"
      aria-modal="true"
      aria-labelledby="logic-compare-title"
    >
      <div className="w-full max-w-2xl rounded-box border border-base-300 bg-base-100 p-5 shadow-xl">
        <div className="flex items-start justify-between gap-3">
          <div>
            <h2
              id="logic-compare-title"
              className="flex items-center gap-2 text-base font-semibold"
            >
              <Columns2 className="h-4 w-4 text-primary" />
              {t('keybind_preview.title', 'Keybind Preview')}
            </h2>
            <p className="mt-0.5 text-xs text-base-content/70">
              {t(
                'keybind_preview.desc',
                'See which shortcuts this mod provides and how they cycle in-game.',
              )}
            </p>
          </div>
          <button
            type="button"
            className="btn btn-ghost btn-sm btn-square"
            aria-label={t('keybind_preview.close', 'Close')}
            onClick={onClose}
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="mt-4 max-h-[60vh] space-y-2.5 overflow-auto pr-1">
          {entries.length === 0 ? (
            <p className="text-xs text-base-content/70">
              {t('keybind_preview.empty', 'No keybinds detected in this mod.')}
            </p>
          ) : (
            entries.map((entry, idx) => (
              <div
                key={`${entry.title}-${idx}`}
                className="rounded-field border border-base-300 bg-base-200/30 p-3"
              >
                <div className="text-xs font-semibold text-base-content">{entry.title}</div>
                {showCode && (
                  <div className="mt-2.5 grid gap-2.5 md:grid-cols-2">
                    <div>
                      <div className="mb-1 text-[11px] font-medium text-base-content/60">
                        {t('keybind_preview.original', 'Original shortcut')}
                      </div>
                      <pre className="max-h-40 overflow-auto rounded-field border border-base-300 bg-base-200 p-2 font-mono text-[11px]">
                        {entry.originalIni}
                      </pre>
                    </div>
                    <div>
                      <div className="mb-1 text-[11px] font-medium text-base-content/60">
                        {t('keybind_preview.generated', 'Generated action')}
                      </div>
                      <pre className="max-h-40 overflow-auto rounded-field border border-primary/30 bg-primary/5 p-2 font-mono text-[11px]">
                        {entry.generatedIni}
                      </pre>
                    </div>
                  </div>
                )}
              </div>
            ))
          )}
        </div>

        <div className="mt-4 flex items-center justify-between gap-2">
          {entries.length > 0 ? (
            <button
              type="button"
              className="btn btn-ghost btn-xs gap-1 text-base-content/70"
              onClick={() => setShowCode((v) => !v)}
            >
              {showCode ? (
                <ChevronDown className="h-3.5 w-3.5" />
              ) : (
                <ChevronRight className="h-3.5 w-3.5" />
              )}
              {showCode ? 'Hide details' : 'Show raw details'}
            </button>
          ) : (
            <span />
          )}
          <button type="button" className="btn btn-ghost btn-sm" onClick={onClose}>
            {t('keybind_preview.close', 'Close')}
          </button>
        </div>
      </div>
    </div>
  );
}
