import { ChevronRight, Plus, Trash2, Wand2 } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import type {
  AutoVariantLibraryKind,
  AutoVariantPreviewDto,
  AutoVariantRuleDto,
} from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import { toast } from '@/shared/ui/toast';

const TRIGGER_OPTIONS: Array<{ value: AutoVariantLibraryKind; labelKey: string }> = [
  { value: 'region', labelKey: 'preview:auto_variant.trigger_region' },
  { value: 'health_bar', labelKey: 'preview:auto_variant.trigger_health_bar' },
  { value: 'tracking', labelKey: 'preview:auto_variant.trigger_tracking' },
  { value: 'offset', labelKey: 'preview:auto_variant.trigger_offset' },
];

const OPERATOR_OPTIONS: Array<{ value: string; labelKey: string }> = [
  { value: '==', labelKey: 'preview:auto_variant.op_eq' },
  { value: '!=', labelKey: 'preview:auto_variant.op_neq' },
  { value: '<=', labelKey: 'preview:auto_variant.op_lte' },
  { value: '>=', labelKey: 'preview:auto_variant.op_gte' },
  { value: '<', labelKey: 'preview:auto_variant.op_lt' },
  { value: '>', labelKey: 'preview:auto_variant.op_gt' },
];

interface AutoVariantSectionProps {
  gameId: string;
  folderPath: string;
  disabled?: boolean;
  onMutated?: () => void;
}

export function AutoVariantSection({
  gameId,
  folderPath,
  disabled = false,
  onMutated,
}: AutoVariantSectionProps) {
  const { t } = useTranslation(['preview', 'common']);
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [allowMissing, setAllowMissing] = useState(false);
  const [preview, setPreview] = useState<AutoVariantPreviewDto | null>(null);
  const [rules, setRules] = useState<AutoVariantRuleDto[]>([
    { library: 'region', operator: '==', value: '1', target_variant: 0 },
  ]);

  const updateRule = (idx: number, patch: Partial<AutoVariantRuleDto>) => {
    setRules((prev) => prev.map((rule, i) => (i === idx ? { ...rule, ...patch } : rule)));
  };

  const handlePreview = async () => {
    setBusy(true);
    try {
      const next = await commands.previewAutoVariant(gameId, rules);
      setPreview(next);
    } catch (error) {
      toast.error(formatAppError(error));
    } finally {
      setBusy(false);
    }
  };

  const handleApply = async () => {
    setBusy(true);
    try {
      await commands.applyAutoVariant(gameId, folderPath, rules, allowMissing);
      toast.success(t('preview:auto_variant.saved_toast'));
      setPreview(null);
      onMutated?.();
    } catch (error) {
      toast.error(formatAppError(error));
    } finally {
      setBusy(false);
    }
  };

  const handleRemove = async () => {
    setBusy(true);
    try {
      const removed = await commands.removeAutoVariant(gameId, folderPath);
      if (removed) {
        toast.success(t('preview:auto_variant.removed_toast'));
        onMutated?.();
      } else {
        toast.info(t('preview:auto_variant.not_found_toast'));
      }
      setPreview(null);
    } catch (error) {
      toast.error(formatAppError(error));
    } finally {
      setBusy(false);
    }
  };

  const isDisabled = disabled || busy;

  return (
    <div className="rounded-2xl border border-base-content/10 bg-base-200/35 px-4 py-3 text-xs">
      <button
        type="button"
        className="flex w-full items-center justify-between gap-2 text-left"
        aria-expanded={open}
        onClick={() => setOpen((prev) => !prev)}
      >
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-1.5 font-semibold text-base-content/90">
            <Wand2 size={14} className="shrink-0 text-primary" aria-hidden="true" />
            <span>{t('preview:auto_variant.title', 'Auto-switch outfit rules')}</span>
          </div>
          <p className="text-[11px] opacity-70">
            {t(
              'preview:auto_variant.desc',
              'Automatically change variants based on map region, HP, or character state.',
            )}
          </p>
        </div>
        <ChevronRight
          size={15}
          aria-hidden="true"
          className={`shrink-0 text-base-content/55 transition-transform duration-150 ${
            open ? 'rotate-90' : ''
          }`}
        />
      </button>

      {open && (
        <div className="mt-3 space-y-2.5 border-t border-base-content/10 pt-3">
          {rules.map((rule, idx) => (
            <div
              key={idx}
              className="grid grid-cols-1 gap-2 rounded-lg border border-base-content/10 bg-base-100/50 p-2.5 sm:grid-cols-[1fr_1fr_76px_76px_auto] sm:items-end"
            >
              <label className="flex flex-col gap-1">
                <span className="text-[11px] text-base-content/65">
                  {t('preview:auto_variant.when', 'When')}
                </span>
                <select
                  className="select select-bordered select-xs w-full"
                  value={rule.library}
                  disabled={isDisabled}
                  onChange={(e) =>
                    updateRule(idx, { library: e.target.value as AutoVariantLibraryKind })
                  }
                >
                  {TRIGGER_OPTIONS.map((opt) => (
                    <option key={opt.value} value={opt.value}>
                      {t(opt.labelKey)}
                    </option>
                  ))}
                </select>
              </label>

              <label className="flex flex-col gap-1">
                <span className="text-[11px] text-base-content/65">
                  {t('preview:auto_variant.condition', 'Condition')}
                </span>
                <select
                  className="select select-bordered select-xs w-full"
                  value={rule.operator}
                  disabled={isDisabled}
                  onChange={(e) => updateRule(idx, { operator: e.target.value })}
                >
                  {OPERATOR_OPTIONS.map((opt) => (
                    <option key={opt.value} value={opt.value}>
                      {t(opt.labelKey)}
                    </option>
                  ))}
                </select>
              </label>

              <label className="flex flex-col gap-1">
                <span className="text-[11px] text-base-content/65">
                  {t('preview:auto_variant.value', 'Value')}
                </span>
                <input
                  type="text"
                  className="input input-bordered input-xs w-full font-mono"
                  value={rule.value}
                  disabled={isDisabled}
                  onChange={(e) => updateRule(idx, { value: e.target.value })}
                />
              </label>

              <label className="flex flex-col gap-1">
                <span className="text-[11px] text-base-content/65">
                  {t('preview:auto_variant.target_variant', 'Use look #')}
                </span>
                <input
                  type="number"
                  min={0}
                  className="input input-bordered input-xs w-full font-mono"
                  value={rule.target_variant}
                  disabled={isDisabled}
                  onChange={(e) => updateRule(idx, { target_variant: Number(e.target.value) || 0 })}
                />
              </label>

              <div className="flex justify-end">
                {rules.length > 1 && (
                  <button
                    type="button"
                    className="btn btn-ghost btn-square btn-xs text-base-content/60 hover:text-error"
                    aria-label={t('preview:mod_tooling.remove_rule', 'Remove rule')}
                    disabled={isDisabled}
                    onClick={() => setRules((prev) => prev.filter((_, i) => i !== idx))}
                  >
                    <Trash2 size={13} aria-hidden="true" />
                  </button>
                )}
              </div>
            </div>
          ))}

          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex flex-wrap items-center gap-3">
              <button
                type="button"
                className="btn btn-outline btn-xs gap-1"
                disabled={isDisabled}
                onClick={() =>
                  setRules((prev) => [
                    ...prev,
                    { library: 'region', operator: '==', value: '1', target_variant: 0 },
                  ])
                }
              >
                <Plus size={12} aria-hidden="true" />
                {t('preview:mod_tooling.add_rule', 'Add rule')}
              </button>
              <label className="flex cursor-pointer items-center gap-1.5 text-[11px] text-base-content/70">
                <input
                  type="checkbox"
                  className="checkbox checkbox-xs"
                  checked={allowMissing}
                  disabled={isDisabled}
                  onChange={(e) => setAllowMissing(e.target.checked)}
                />
                <span>
                  {t('preview:auto_variant.allow_missing', 'Allow missing helper libraries')}
                </span>
              </label>
            </div>

            <div className="flex flex-wrap items-center gap-1.5">
              <button
                type="button"
                className="btn btn-ghost btn-xs"
                disabled={isDisabled}
                onClick={() => void handleRemove()}
              >
                {t('common:actions.remove', 'Remove')}
              </button>
              <button
                type="button"
                className="btn btn-outline btn-xs"
                disabled={isDisabled}
                onClick={() => void handlePreview()}
              >
                {t('preview:mod_tooling.preview', 'Preview')}
              </button>
              <button
                type="button"
                className="btn btn-primary btn-xs"
                disabled={isDisabled}
                onClick={() => void handleApply()}
              >
                {t('preview:auto_variant.save_rules', 'Save rules')}
              </button>
            </div>
          </div>

          {preview && (
            <div className="space-y-1.5 rounded-lg border border-base-content/10 bg-base-100/70 p-2.5">
              {preview.missing_libraries.length > 0 && (
                <p className="text-[11px] text-warning">
                  {t('preview:auto_variant.missing_libs', {
                    libs: preview.missing_libraries.join(', '),
                    defaultValue: 'Missing helper libraries: {{libs}}',
                  })}
                </p>
              )}
              <details>
                <summary className="cursor-pointer select-none text-[11px] font-medium text-base-content/70">
                  {t('preview:auto_variant.generated_details', 'Generated rule details')}
                </summary>
                <pre className="mt-1.5 max-h-36 overflow-auto rounded bg-base-200/70 p-2 font-mono text-[11px]">
                  {preview.generated_ini}
                </pre>
              </details>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
