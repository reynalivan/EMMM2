import { useState } from 'react';
import { formatAppError } from '@/shared/lib/appError';
import { toast } from '@/shared/ui/toast';
import {
  deleteCustomRecipe,
  exportRecipesJson,
  importRecipesJson,
  loadSavedRecipes,
  saveCustomRecipe,
  type StudioRecipePreset,
} from '../components/presetStorage';

export function useStudioRecipes(t: (key: string, params?: Record<string, unknown>) => string) {
  const [recipes, setRecipes] = useState<StudioRecipePreset[]>(() => loadSavedRecipes());

  const handleSaveRecipe = (
    name: string,
    payload: Omit<StudioRecipePreset, 'id' | 'builtIn' | 'name'>,
  ) => {
    const clean = name.trim();
    if (!clean) return;
    const { recipes: next, persisted } = saveCustomRecipe({ name: clean, ...payload });
    setRecipes(next);
    if (persisted) {
      toast.success(t('glossy_skin.recipe_saved', { name: clean }));
      return;
    }
    toast.warning(t('glossy_skin.recipe_not_persisted', { name: clean }));
  };

  const handleDeleteRecipe = (id: string) => {
    setRecipes(deleteCustomRecipe(id));
  };

  const handleExportRecipes = () => {
    try {
      const json = exportRecipesJson(recipes);
      const blob = new Blob([json], { type: 'application/json' });
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = 'emmm-material-recipes.json';
      a.click();
      URL.revokeObjectURL(url);
      toast.success(t('glossy_skin.recipes_exported'));
    } catch (err) {
      toast.error(formatAppError(err));
    }
  };

  const handleImportRecipes = async (file: File) => {
    try {
      const text = await file.text();
      const { recipes: next, imported } = importRecipesJson(text);
      setRecipes(next);
      toast.success(t('glossy_skin.recipes_imported', { count: imported }));
    } catch (err) {
      toast.error(formatAppError(err));
    }
  };

  return {
    recipes,
    handleSaveRecipe,
    handleDeleteRecipe,
    handleExportRecipes,
    handleImportRecipes,
  };
}
