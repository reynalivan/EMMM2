import { useCallback, useRef, useState } from 'react';
import {
  BookmarkPlus,
  Check,
  Download,
  MoreHorizontal,
  PersonStanding,
  Trash2,
  Upload,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useDismissOnOutside } from '@/shared/hooks/useDismissOnOutside';
import { buildOklchSphereGradient } from '../skinTanColor';
import type { StudioRecipePreset } from './presetStorage';

interface LooksTabProps {
  busy: boolean;
  recipes: StudioRecipePreset[];
  activeRecipeId: string | null;
  onApplyRecipe: (recipe: StudioRecipePreset) => void;
  onSaveRecipe: (name: string) => void;
  onDeleteRecipe: (id: string) => void;
  onExportRecipes: () => void;
  onImportRecipes: (file: File) => void;
}

export function LooksTab({
  busy,
  recipes,
  activeRecipeId,
  onApplyRecipe,
  onSaveRecipe,
  onDeleteRecipe,
  onExportRecipes,
  onImportRecipes,
}: LooksTabProps) {
  const { t } = useTranslation('common');
  const [savingRecipe, setSavingRecipe] = useState(false);
  const [recipeName, setRecipeName] = useState('');
  const [menuOpen, setMenuOpen] = useState(false);
  const importInputRef = useRef<HTMLInputElement | null>(null);
  const menuRef = useRef<HTMLDivElement | null>(null);
  const closeMenu = useCallback(() => setMenuOpen(false), []);
  useDismissOnOutside(menuOpen, menuRef, closeMenu);

  const commitSave = () => {
    if (!recipeName.trim()) return;
    onSaveRecipe(recipeName);
    setRecipeName('');
    setSavingRecipe(false);
  };

  return (
    <div className="flex flex-col gap-4">
      <div className="flex items-center justify-between gap-2">
        <div>
          <h3 className="text-[13px] font-semibold">{t('glossy_skin.tab_looks')}</h3>
          <p className="text-[11px] opacity-65">{t('glossy_skin.looks_subtitle')}</p>
        </div>
        <div ref={menuRef} className="relative">
          <button
            type="button"
            className="btn btn-ghost btn-sm h-7 min-h-7 px-2 opacity-75 hover:opacity-100"
            aria-label={t('glossy_skin.looks_more')}
            aria-expanded={menuOpen}
            onClick={() => setMenuOpen((prev) => !prev)}
          >
            <MoreHorizontal size={15} aria-hidden="true" />
          </button>
          <input
            ref={importInputRef}
            type="file"
            accept="application/json,.json"
            className="hidden"
            onChange={(e) => {
              const file = e.target.files?.[0];
              if (file) onImportRecipes(file);
              e.target.value = '';
            }}
          />
          {menuOpen && (
            <div className="absolute right-0 z-20 mt-1 flex w-44 flex-col gap-0.5 rounded-xl border border-base-content/15 bg-base-100 p-1.5 shadow-lg">
              <button
                type="button"
                className="btn btn-ghost btn-xs justify-start gap-2"
                onClick={() => {
                  setMenuOpen(false);
                  onExportRecipes();
                }}
              >
                <Download size={12} aria-hidden="true" />
                {t('glossy_skin.export_recipes')}
              </button>
              <button
                type="button"
                className="btn btn-ghost btn-xs justify-start gap-2"
                onClick={() => {
                  setMenuOpen(false);
                  importInputRef.current?.click();
                }}
              >
                <Upload size={12} aria-hidden="true" />
                {t('glossy_skin.import_recipes')}
              </button>
            </div>
          )}
        </div>
      </div>

      <div className="grid grid-cols-2 gap-3">
        {recipes.map((recipe) => {
          const isActive = activeRecipeId === recipe.id;
          const activeRecolorList =
            recipe.recolorLayers && recipe.recolorLayers.length > 0
              ? recipe.recolorLayers.filter((l) => l.target !== 'off')
              : recipe.recolor.target !== 'off'
                ? [recipe.recolor]
                : [];
          const accentColor =
            activeRecolorList.length > 0
              ? activeRecolorList[0]!.target_hex
              : recipe.outfitFinish === 'latex'
                ? '#27272a'
                : recipe.wetFx.preset !== 'off'
                  ? '#38bdf8'
                  : null;
          const skinGrad = buildOklchSphereGradient(recipe.skinTanAmount, recipe.skinTanUndertone);
          const summaryParts: string[] = [];
          if (recipe.level !== 'none') summaryParts.push(recipe.level.replace('level_', 'Lv '));
          if (recipe.skinTanAmount !== 0) {
            summaryParts.push(
              `Tan ${recipe.skinTanAmount > 0 ? `+${recipe.skinTanAmount}` : recipe.skinTanAmount}%`,
            );
          }
          if (recipe.wetFx.preset !== 'off') summaryParts.push('Wet');
          if (activeRecolorList.length > 1) summaryParts.push(`${activeRecolorList.length} Colors`);
          else if (activeRecolorList.length === 1) summaryParts.push('Color');

          return (
            <div
              key={recipe.id}
              className={`group relative overflow-hidden rounded-2xl border transition-all ${
                isActive
                  ? 'border-primary bg-primary/8 ring-1 ring-primary/40 shadow-sm'
                  : 'border-base-content/10 bg-base-200/35 hover:border-primary/45 hover:bg-primary/5'
              }`}
            >
              <button
                type="button"
                disabled={busy}
                aria-pressed={isActive}
                className="flex w-full flex-col text-left"
                onClick={() => onApplyRecipe(recipe)}
              >
                {/* Mini visual swatch banner showing skin tone, gloss sheen & accent */}
                <div
                  aria-hidden="true"
                  className="relative h-12 w-full overflow-hidden border-b border-base-content/10"
                  style={{
                    backgroundImage: accentColor
                      ? `linear-gradient(125deg, transparent 58%, ${accentColor} 58%), ${skinGrad}`
                      : skinGrad,
                  }}
                >
                  {recipe.level !== 'none' && (
                    <span
                      className="pointer-events-none absolute inset-0"
                      style={{
                        backgroundImage:
                          'radial-gradient(ellipse at 26% 30%, rgba(255,255,255,0.55) 0%, rgba(255,255,255,0) 60%)',
                      }}
                    />
                  )}
                  {isActive && (
                    <span className="absolute top-1.5 left-1.5 inline-flex h-5 w-5 items-center justify-center rounded-full bg-primary text-primary-content shadow">
                      <Check size={11} aria-hidden="true" />
                    </span>
                  )}
                  {recipe.bodyShape && (
                    <span className="badge badge-accent badge-xs absolute right-1.5 bottom-1.5 gap-0.5 shadow-sm">
                      <PersonStanding size={10} aria-hidden="true" />
                    </span>
                  )}
                </div>
                <div className="w-full min-w-0 px-3 py-2.5">
                  <div className="truncate text-xs font-semibold">{recipe.name}</div>
                  <div className="truncate text-[11px] opacity-65">
                    {summaryParts.length > 0
                      ? summaryParts.join(' · ')
                      : t('glossy_skin.active_normal')}
                  </div>
                </div>
              </button>
              {!recipe.builtIn && (
                <button
                  type="button"
                  className="btn btn-circle btn-ghost btn-xs absolute top-1.5 right-1.5 bg-base-100/80 opacity-0 transition-opacity hover:text-error group-hover:opacity-100"
                  aria-label={t('actions.delete')}
                  onClick={() => onDeleteRecipe(recipe.id)}
                >
                  <Trash2 size={11} aria-hidden="true" />
                </button>
              )}
            </div>
          );
        })}

        {savingRecipe ? (
          <div className="flex flex-col justify-between gap-2 rounded-2xl border border-primary/40 bg-primary/5 p-3">
            <input
              type="text"
              value={recipeName}
              placeholder={t('glossy_skin.preset_name_placeholder')}
              className="input input-bordered input-xs h-7 w-full px-2 text-xs"
              onChange={(e) => setRecipeName(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter') commitSave();
                else if (e.key === 'Escape') setSavingRecipe(false);
              }}
            />
            <div className="flex items-center justify-end gap-1.5">
              <button
                type="button"
                className="btn btn-ghost btn-xs"
                onClick={() => setSavingRecipe(false)}
              >
                {t('actions.cancel')}
              </button>
              <button type="button" className="btn btn-primary btn-xs" onClick={commitSave}>
                {t('actions.save')}
              </button>
            </div>
          </div>
        ) : (
          <button
            type="button"
            disabled={busy}
            className="flex min-h-[100px] flex-col items-center justify-center gap-1.5 rounded-2xl border border-dashed border-base-content/20 bg-base-200/20 p-3 text-xs opacity-75 transition-colors hover:border-primary/50 hover:bg-primary/5 hover:opacity-100"
            onClick={() => setSavingRecipe(true)}
          >
            <BookmarkPlus size={18} aria-hidden="true" />
            <span className="font-medium">{t('glossy_skin.save_preset')}</span>
          </button>
        )}
      </div>
    </div>
  );
}
