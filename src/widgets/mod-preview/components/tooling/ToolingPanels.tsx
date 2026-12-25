import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { QuickIniPatchKind, QuickPatchPreviewDto } from '@/shared/api/tauri/bindings.gen';

const PATCH_KINDS: QuickIniPatchKind[] = [
  'outline_thickness',
  'transparency',
  'global_to_cn',
  'cn_to_global',
  'legacy_hash_fix',
];

interface ToolingPanelsProps {
  busy: boolean;
  hasBackups?: boolean;
  outlineValue: string;
  setOutlineValue: (value: string) => void;
  transparencyValue: string;
  setTransparencyValue: (value: string) => void;
  patchPreview: QuickPatchPreviewDto | null;
  onPatchPreview: (kind: QuickIniPatchKind) => void;
  onPatchApply: () => void;
  onPatchRestore: () => void;
}

export function ToolingPanels({
  busy,
  hasBackups = true,
  outlineValue,
  setOutlineValue,
  transparencyValue,
  setTransparencyValue,
  patchPreview,
  onPatchPreview,
  onPatchApply,
  onPatchRestore,
}: ToolingPanelsProps) {
  const { t } = useTranslation(['preview']);
  const [selectedPatch, setSelectedPatch] = useState<QuickIniPatchKind>('outline_thickness');

  const patchLabel = (kind: QuickIniPatchKind) => {
    switch (kind) {
      case 'outline_thickness':
        return t('preview:mod_tooling.outline');
      case 'transparency':
        return t('preview:mod_tooling.transparency');
      case 'global_to_cn':
        return t('preview:mod_tooling.global_to_cn');
      case 'cn_to_global':
        return t('preview:mod_tooling.cn_to_global');
      case 'legacy_hash_fix':
        return t('preview:mod_tooling.legacy_hash_fix');
    }
  };

  const isGlobalCn = selectedPatch === 'global_to_cn' || selectedPatch === 'cn_to_global';

  return (
    <div className="space-y-2.5 text-xs">
      <div className="flex flex-wrap items-end gap-2">
        <label className="flex min-w-36 flex-1 flex-col gap-1">
          <span className="text-[11px] font-medium text-base-content/70">
            {t('preview:mod_tooling.patch_select_label')}
          </span>
          <select
            className="select select-bordered select-xs w-full"
            aria-label={t('preview:mod_tooling.patch_select_label')}
            value={selectedPatch}
            onChange={(e) => setSelectedPatch(e.target.value as QuickIniPatchKind)}
          >
            {PATCH_KINDS.map((kind) => (
              <option key={kind} value={kind}>
                {patchLabel(kind)}
              </option>
            ))}
          </select>
        </label>
        <button
          type="button"
          className="btn btn-xs btn-outline"
          disabled={busy}
          onClick={() => onPatchPreview(selectedPatch)}
        >
          {t('preview:mod_tooling.preview')}
        </button>
        {hasBackups && (
          <button
            type="button"
            className="btn btn-xs btn-ghost"
            disabled={busy}
            onClick={onPatchRestore}
          >
            {t('preview:mod_tooling.restore_backup')}
          </button>
        )}
      </div>

      {selectedPatch === 'outline_thickness' && (
        <label className="flex flex-col gap-1">
          <span className="text-[11px] text-base-content/70">
            {t('preview:mod_tooling.outline_value')}
          </span>
          <div className="flex items-center gap-2">
            <input
              type="range"
              min={0}
              max={10}
              step={0.1}
              className="range range-xs range-primary flex-1"
              value={Number(outlineValue) || 0}
              onChange={(e) => setOutlineValue(e.target.value)}
            />
            <input
              type="text"
              className="input input-bordered input-xs w-14 font-mono"
              value={outlineValue}
              aria-label={t('preview:mod_tooling.outline_value')}
              onChange={(e) => setOutlineValue(e.target.value)}
            />
          </div>
        </label>
      )}

      {selectedPatch === 'transparency' && (
        <label className="flex flex-col gap-1">
          <span className="text-[11px] text-base-content/70">
            {t('preview:mod_tooling.transparency_value')}
          </span>
          <div className="flex items-center gap-2">
            <input
              type="range"
              min={0}
              max={1}
              step={0.05}
              className="range range-xs range-primary flex-1"
              value={Number(transparencyValue) || 0}
              onChange={(e) => setTransparencyValue(e.target.value)}
            />
            <input
              type="text"
              className="input input-bordered input-xs w-14 font-mono"
              value={transparencyValue}
              aria-label={t('preview:mod_tooling.transparency_value')}
              onChange={(e) => setTransparencyValue(e.target.value)}
            />
          </div>
        </label>
      )}

      {isGlobalCn && (
        <p className="text-[11px] text-base-content/60">
          {t('preview:mod_tooling.global_cn_note')}
        </p>
      )}

      {patchPreview && (
        <div className="space-y-1.5 rounded-md border border-base-content/10 bg-base-100 p-2.5">
          <p className={patchPreview.supported ? 'text-success' : 'text-warning'}>
            {patchPreview.message}
          </p>
          {patchPreview.files.length > 0 && (
            <details className="rounded border border-base-content/10 bg-base-200/30 px-2 py-1">
              <summary className="cursor-pointer select-none text-[11px] font-medium text-base-content/70">
                {t('preview:mod_tooling.show_details')}
              </summary>
              <div className="mt-1 space-y-1">
                {patchPreview.files.map((f) => (
                  <pre key={f.relative_path} className="max-h-24 overflow-auto font-mono">
                    {f.relative_path}:{'\n'}
                    {f.sample_diff.join('\n')}
                  </pre>
                ))}
              </div>
            </details>
          )}
          {patchPreview.supported && (
            <button
              type="button"
              className="btn btn-xs btn-primary"
              disabled={busy}
              onClick={onPatchApply}
            >
              {t('preview:mod_tooling.apply')}
            </button>
          )}
        </div>
      )}
    </div>
  );
}
