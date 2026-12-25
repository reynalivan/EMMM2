import { useEffect, useState } from 'react';
import { Check, FolderGit2, KeyRound, Loader2, Pencil, Plus, Trash2, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { formatKeybindDisplay } from '@/shared/lib/keybindLabels';
import type { StudioVariantEntry, StudioVariantsManifest } from '@/shared/api/tauri/bindings.gen';
import { AdvancedKeybindModal } from '@/shared/ui/keybind';

interface VariantsSidebarProps {
  manifest: StudioVariantsManifest;
  existingModVariants?: string[];
  activeModVariant?: string | null;
  activeVariantId: string | 'original' | 'draft';
  isActiveDirty: boolean;
  busy: boolean;
  onSelectOriginal: () => void;
  onSelectModVariant?: (folderName: string) => void;
  onSelectVariant: (variant: StudioVariantEntry) => void;
  onStartNewVariant: (name: string) => void;
  onRenameVariant: (variant: StudioVariantEntry, nextName: string) => void;
  onDeleteVariant: (variantId: string) => void;
  onSaveHotkeys: (cycleKey: string, cycleBack: string) => void;
}

const DEFAULT_CYCLE_KEY = 'ctrl alt v';
const DEFAULT_CYCLE_BACK = 'ctrl alt shift v';

export function VariantsSidebar({
  manifest,
  existingModVariants = [],
  activeModVariant = null,
  activeVariantId,
  isActiveDirty,
  busy,
  onSelectOriginal,
  onSelectModVariant,
  onSelectVariant,
  onStartNewVariant,
  onRenameVariant,
  onDeleteVariant,
  onSaveHotkeys,
}: VariantsSidebarProps) {
  const { t } = useTranslation('common');
  const [addingName, setAddingName] = useState<string | null>(null);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editingName, setEditingName] = useState('');
  const normalizedManifestNext = (manifest.cycle_key || DEFAULT_CYCLE_KEY).trim().toLowerCase();
  const normalizedManifestBack = (manifest.cycle_back || DEFAULT_CYCLE_BACK).trim().toLowerCase();
  const [nextKey, setNextKey] = useState(manifest.cycle_key || DEFAULT_CYCLE_KEY);
  const [backKey, setBackKey] = useState(manifest.cycle_back || DEFAULT_CYCLE_BACK);
  const [keyModalTarget, setKeyModalTarget] = useState<'next' | 'back' | null>(null);

  useEffect(() => {
    setNextKey(manifest.cycle_key || DEFAULT_CYCLE_KEY);
    setBackKey(manifest.cycle_back || DEFAULT_CYCLE_BACK);
  }, [manifest.cycle_back, manifest.cycle_key]);

  const hotkeysDirty =
    nextKey.trim().toLowerCase() !== normalizedManifestNext ||
    backKey.trim().toLowerCase() !== normalizedManifestBack;

  const summarizeVariant = (v: StudioVariantEntry): string => {
    const parts: string[] = [];
    if (v.glossy_params.preset !== 'none') {
      parts.push(v.glossy_params.preset.replace('level_', 'Lv '));
    }
    if ((v.glossy_params.skin_tan_amount ?? 0) > 0) {
      parts.push(`Tan +${v.glossy_params.skin_tan_amount}%`);
    }
    if (v.glossy_params.wet_fx?.preset && v.glossy_params.wet_fx.preset !== 'off') {
      parts.push('Wet');
    }
    if (
      (v.glossy_params.recolor_layers ?? []).some(
        (l) => l.target !== 'off' && (l.strength ?? 0) > 0,
      ) ||
      (v.glossy_params.recolor?.target !== 'off' && (v.glossy_params.recolor?.strength ?? 0) > 0)
    ) {
      parts.push('Color');
    }
    if (
      v.body_params &&
      (v.body_params.chest !== 0 ||
        v.body_params.waist_belly !== 0 ||
        v.body_params.hips !== 0 ||
        v.body_params.thighs !== 0)
    ) {
      parts.push('Body');
    }
    return parts.length > 0 ? parts.join(' · ') : t('glossy_skin.active_normal');
  };

  const variantList = manifest.variants ?? [];

  return (
    <aside className="flex min-h-0 w-52 shrink-0 flex-col border-r border-base-content/10 bg-base-100 xl:w-56">
      <div className="flex items-center justify-between border-b border-base-content/10 px-3.5 py-2.5">
        <span className="text-[11px] font-semibold uppercase tracking-wide opacity-65">
          {t('glossy_skin.variants_title')}
        </span>
        <span className="badge badge-ghost badge-xs font-mono">
          {variantList.length + existingModVariants.length + 1}
        </span>
      </div>

      <div className="min-h-0 flex-1 space-y-1.5 overflow-y-auto p-2.5 [scrollbar-gutter:stable]">
        {/* Original baseline */}
        <button
          type="button"
          disabled={busy}
          aria-pressed={activeVariantId === 'original'}
          className={`flex w-full flex-col items-start gap-0.5 rounded-xl border px-3 py-2 text-left transition-colors ${
            activeVariantId === 'original'
              ? 'border-primary bg-primary/10 text-primary'
              : 'border-base-content/10 bg-base-200/30 hover:border-base-content/25'
          }`}
          onClick={onSelectOriginal}
        >
          <span className="text-xs font-semibold">{t('glossy_skin.variant_original')}</span>
          <span className="text-[10px] opacity-65">{t('glossy_skin.variant_base_hint')}</span>
        </button>

        {variantList.map((variant) => {
          const isSelected = activeVariantId === variant.id;
          const isEditing = editingId === variant.id;
          return (
            <div
              key={variant.id}
              className={`group rounded-xl border px-2.5 py-2 transition-colors ${
                isSelected
                  ? 'border-primary bg-primary/10'
                  : 'border-base-content/10 bg-base-200/25 hover:border-base-content/25'
              }`}
            >
              {isEditing ? (
                <div className="flex items-center gap-1">
                  <input
                    type="text"
                    value={editingName}
                    className="input input-bordered input-xs h-6 min-w-0 flex-1 px-1.5 text-xs"
                    onChange={(e) => setEditingName(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter' && editingName.trim()) {
                        onRenameVariant(variant, editingName.trim());
                        setEditingId(null);
                      } else if (e.key === 'Escape') {
                        setEditingId(null);
                      }
                    }}
                  />
                  <button
                    type="button"
                    className="btn btn-primary btn-xs h-6 min-h-6 w-6 px-0"
                    aria-label={t('actions.save')}
                    onClick={() => {
                      if (editingName.trim()) {
                        onRenameVariant(variant, editingName.trim());
                        setEditingId(null);
                      }
                    }}
                  >
                    <Check size={11} aria-hidden="true" />
                  </button>
                  <button
                    type="button"
                    className="btn btn-ghost btn-xs h-6 min-h-6 w-6 px-0"
                    aria-label={t('actions.cancel')}
                    onClick={() => setEditingId(null)}
                  >
                    <X size={11} aria-hidden="true" />
                  </button>
                </div>
              ) : (
                <div className="flex items-start justify-between gap-1">
                  <button
                    type="button"
                    disabled={busy}
                    className="min-w-0 flex-1 text-left"
                    onClick={() => onSelectVariant(variant)}
                  >
                    <div className="flex items-center gap-1.5">
                      <span className="truncate text-xs font-semibold">{variant.name}</span>
                      {isSelected && isActiveDirty && (
                        <span
                          className="h-2 w-2 shrink-0 rounded-full bg-warning"
                          title={t('glossy_skin.variant_unsaved_dot')}
                        />
                      )}
                    </div>
                    <div className="truncate text-[10px] opacity-65">
                      {summarizeVariant(variant)}
                    </div>
                  </button>
                  <div className="flex shrink-0 items-center opacity-0 transition-opacity group-focus-within:opacity-100 group-hover:opacity-100">
                    <button
                      type="button"
                      disabled={busy}
                      aria-label={t('glossy_skin.variant_rename')}
                      className="btn btn-ghost btn-xs h-5 min-h-5 w-5 px-0"
                      onClick={() => {
                        setEditingId(variant.id);
                        setEditingName(variant.name);
                      }}
                    >
                      <Pencil size={10} aria-hidden="true" />
                    </button>
                    <button
                      type="button"
                      disabled={busy}
                      aria-label={t('actions.delete')}
                      className="btn btn-ghost btn-xs h-5 min-h-5 w-5 px-0 text-error/80 hover:text-error"
                      onClick={() => onDeleteVariant(variant.id)}
                    >
                      <Trash2 size={10} aria-hidden="true" />
                    </button>
                  </div>
                </div>
              )}
            </div>
          );
        })}

        {existingModVariants.length > 0 && (
          <div className="space-y-1 pt-1">
            <div className="flex items-center gap-1.5 px-1 text-[10px] font-semibold uppercase tracking-wide opacity-55">
              <FolderGit2 size={11} aria-hidden="true" />
              <span>{t('glossy_skin.mod_variants_group')}</span>
            </div>
            {existingModVariants.map((folderName) => {
              const isSelected = activeModVariant === folderName;
              return (
                <button
                  key={folderName}
                  type="button"
                  disabled={busy}
                  aria-pressed={isSelected}
                  title={folderName}
                  className={`flex w-full items-center gap-1.5 rounded-lg border px-2.5 py-1.5 text-left text-[11px] transition-colors ${
                    isSelected
                      ? 'border-info bg-info/12 font-semibold text-info'
                      : 'border-base-content/10 bg-base-200/20 opacity-80 hover:border-base-content/25 hover:opacity-100'
                  }`}
                  onClick={() => onSelectModVariant?.(folderName)}
                >
                  <span className="truncate">{folderName}</span>
                </button>
              );
            })}
          </div>
        )}

        {addingName !== null ? (
          <div className="flex flex-col gap-1.5 rounded-xl border border-primary/40 bg-primary/5 p-2">
            <input
              type="text"
              autoFocus
              value={addingName}
              placeholder={t('glossy_skin.variant_name_placeholder')}
              className="input input-bordered input-xs h-6 w-full px-2 text-xs"
              onChange={(e) => setAddingName(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter' && addingName.trim()) {
                  onStartNewVariant(addingName.trim());
                  setAddingName(null);
                } else if (e.key === 'Escape') {
                  e.stopPropagation();
                  setAddingName(null);
                }
              }}
            />
            <div className="flex justify-end gap-1">
              <button
                type="button"
                className="btn btn-ghost btn-xs h-6 min-h-6 px-2"
                onClick={() => setAddingName(null)}
              >
                {t('actions.cancel')}
              </button>
              <button
                type="button"
                disabled={!addingName.trim() || busy}
                className="btn btn-primary btn-xs h-6 min-h-6 px-2"
                onClick={() => {
                  if (addingName.trim()) {
                    onStartNewVariant(addingName.trim());
                    setAddingName(null);
                  }
                }}
              >
                {t('actions.save')}
              </button>
            </div>
          </div>
        ) : (
          <button
            type="button"
            disabled={busy}
            className="btn btn-outline btn-sm h-8 min-h-8 w-full gap-1.5 border-dashed border-base-content/20 text-xs"
            onClick={() => setAddingName(`Variant ${variantList.length + 1}`)}
          >
            <Plus size={13} aria-hidden="true" />
            {t('glossy_skin.variant_add')}
          </button>
        )}
      </div>

      {/* Shared Cycle Hotkey Editor (reusing AdvancedKeybindModal) */}
      <div className="space-y-2 border-t border-base-content/10 bg-base-200/25 p-3">
        <div className="flex items-center gap-1.5 text-[11px] font-semibold opacity-75">
          <KeyRound size={12} aria-hidden="true" />
          <span>{t('glossy_skin.variant_cycle_title')}</span>
        </div>
        <div className="flex items-center justify-between gap-1.5 text-[10px]">
          <span className="opacity-65">{t('glossy_skin.variant_key_next')}</span>
          <button
            type="button"
            disabled={busy}
            aria-label={t('glossy_skin.variant_key_next')}
            className="btn btn-outline btn-xs h-6 min-h-6 max-w-28 truncate px-2 font-mono text-[10px]"
            onClick={() => setKeyModalTarget('next')}
          >
            {formatKeybindDisplay(nextKey).display}
          </button>
        </div>
        <div className="flex items-center justify-between gap-1.5 text-[10px]">
          <span className="opacity-65">{t('glossy_skin.variant_key_back')}</span>
          <button
            type="button"
            disabled={busy}
            aria-label={t('glossy_skin.variant_key_back')}
            className="btn btn-outline btn-xs h-6 min-h-6 max-w-28 truncate px-2 font-mono text-[10px]"
            onClick={() => setKeyModalTarget('back')}
          >
            {formatKeybindDisplay(backKey).display}
          </button>
        </div>
        {hotkeysDirty && (
          <button
            type="button"
            disabled={busy}
            className="btn btn-primary btn-xs h-6 min-h-6 w-full gap-1"
            onClick={() => onSaveHotkeys(nextKey, backKey)}
          >
            {busy && <Loader2 size={10} className="animate-spin" aria-hidden="true" />}
            {t('actions.save')}
          </button>
        )}
      </div>

      <AdvancedKeybindModal
        isOpen={keyModalTarget !== null}
        initialValue={keyModalTarget === 'back' ? backKey : nextKey}
        objectName={
          keyModalTarget === 'back'
            ? t('glossy_skin.variant_key_back')
            : t('glossy_skin.variant_key_next')
        }
        onClose={() => setKeyModalTarget(null)}
        onApply={(formatted) => {
          if (keyModalTarget === 'back') {
            setBackKey(formatted);
            onSaveHotkeys(nextKey, formatted);
          } else {
            setNextKey(formatted);
            onSaveHotkeys(formatted, backKey);
          }
          setKeyModalTarget(null);
        }}
      />
    </aside>
  );
}
