import { describe, expect, it, vi, beforeEach } from 'vitest';
import { render, screen, fireEvent, waitFor } from '@testing-library/react';
import { BulkModStudioModal } from './BulkModStudioModal';
import { BUILT_IN_RECIPES } from './components/presetStorage';
import { commands } from '@/shared/api/tauri/bindings';

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, params?: Record<string, unknown>) =>
      params ? `${key}:${JSON.stringify(params)}` : key,
  }),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    glossySkinPreview: vi.fn(),
    glossySkinApply: vi.fn(),
    glossySkinRevert: vi.fn(),
  },
}));

vi.mock('@/shared/ui/toast', () => ({
  toast: {
    success: vi.fn(),
    error: vi.fn(),
    info: vi.fn(),
    warning: vi.fn(),
  },
}));

describe('BulkModStudioModal', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    window.localStorage.clear();
  });

  it('applies selected level to all targeted mods sequentially', async () => {
    vi.mocked(commands.glossySkinPreview).mockResolvedValue({
      game_type: 0,
      supported: true,
      unsupported_reason: null,
      has_any_backup: false,
      has_own_face_diffuse: true,
      auto_face_available: false,
      auto_face_source: null,
      auto_face_hash: null,
      active_state: null,
      entries: [
        {
          rel_path: 'BodyLightMap.dds',
          target_kind: 'gimi_light_map',
          paired_diffuse_rel_path: null,
          width: 2048,
          height: 2048,
          skin_coverage_pct: 30,
          has_backup: false,
          recommended: true,
          mask_preview_data_url: null,
        },
      ],
    });
    vi.mocked(commands.glossySkinApply).mockResolvedValue({
      applied: 1,
      skipped: 0,
      failed: 0,
      errors: [],
      warnings: [],
    });

    const onMutated = vi.fn();
    render(
      <BulkModStudioModal
        targets={[
          { gameId: 'gi-1', folderPath: 'C:/mods/A', folderName: 'Mod A' },
          { gameId: 'gi-1', folderPath: 'C:/mods/B', folderName: 'Mod B' },
        ]}
        onClose={vi.fn()}
        onMutated={onMutated}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: /glossy_skin\.bulk_apply_all/ }));

    await waitFor(() => {
      expect(commands.glossySkinApply).toHaveBeenCalledTimes(2);
      expect(onMutated).toHaveBeenCalledTimes(2);
    });
  });

  it('reverts all targeted mods when Normal is selected', async () => {
    vi.mocked(commands.glossySkinRevert).mockResolvedValue({
      restored: 1,
      failed: 0,
      errors: [],
    });

    render(
      <BulkModStudioModal
        targets={[
          { gameId: 'gi-1', folderPath: 'C:/mods/A', folderName: 'Mod A' },
          { gameId: 'gi-1', folderPath: 'C:/mods/B', folderName: 'Mod B' },
        ]}
        onClose={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.levels.off' }));
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.bulk_revert_all' }));

    await waitFor(() => {
      expect(commands.glossySkinRevert).toHaveBeenCalledTimes(2);
    });
  });

  it('clears hidden recipe overrides cleanly, shows bodyShape notice, and clears stale chip on manual clicks', async () => {
    vi.mocked(commands.glossySkinRevert).mockResolvedValue({
      restored: 1,
      failed: 0,
      errors: [],
    });

    render(
      <BulkModStudioModal
        targets={[{ gameId: 'gi-1', folderPath: 'C:/mods/A', folderName: 'Mod A' }]}
        onClose={vi.fn()}
      />,
    );

    // Apply Beach Hourglass (has bodyShape + skinContourAmount + wetFx)
    fireEvent.click(screen.getByRole('button', { name: 'Beach Hourglass' }));
    expect(screen.getByText('glossy_skin.bulk_body_shape_ignored')).toBeTruthy();

    // Manually clicking Level clears the active recipe highlight chip
    fireEvent.click(screen.getByRole('button', { name: 'Lv 2' }));
    const beachBtn = screen.getByRole('button', { name: 'Beach Hourglass' });
    expect(beachBtn.classList.contains('btn-primary')).toBe(false);
    expect(beachBtn.getAttribute('aria-pressed')).toBe('false');

    // Apply Latex Midnight (sets hidden contour=20 and outfit recolor)
    fireEvent.click(screen.getByRole('button', { name: 'Latex Midnight' }));
    // Clicking Restore Original clears hidden overrides so Bulk Revert All becomes immediately available
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.bulk_reset_original' }));
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.bulk_revert_all' }));

    await waitFor(() => {
      expect(commands.glossySkinRevert).toHaveBeenCalledWith('gi-1', 'C:/mods/A');
    });
  });

  it('auto-selects hair entries and forwards V3 params + custom intensities from saved recipe', async () => {
    window.localStorage.setItem(
      'emmm:material-studio-presets:v1',
      JSON.stringify([
        {
          ...BUILT_IN_RECIPES[0],
          id: 'custom-hair-v3',
          name: 'Sakura Hair V3',
          builtIn: false,
          level: 'custom',
          redIntensity: 205,
          blueSharpness: 112,
          skinHighlightIntensity: 70,
          skinHighlightTone: 'warm_gold',
          stockingSheer: 50,
          stockingTarget: 'leg_skin',
          recolor: { target: 'hair', preset: 'sakura', target_hex: '#f49cb8', strength: 90 },
          recolorLayers: [
            { target: 'hair', preset: 'sakura', target_hex: '#f49cb8', strength: 90 },
          ],
        },
      ]),
    );
    vi.mocked(commands.glossySkinPreview).mockResolvedValue({
      game_type: 0,
      supported: true,
      unsupported_reason: null,
      has_any_backup: false,
      has_own_face_diffuse: true,
      auto_face_available: false,
      auto_face_source: null,
      auto_face_hash: null,
      active_state: null,
      entries: [
        {
          rel_path: 'AmberBodyLightMap.dds',
          target_kind: 'gimi_light_map',
          paired_diffuse_rel_path: 'AmberBodyDiffuse.dds',
          width: 2048,
          height: 2048,
          skin_coverage_pct: 32,
          has_backup: false,
          recommended: true,
          mask_preview_data_url: null,
        },
        {
          rel_path: 'AmberHeadLightMap.dds',
          target_kind: 'gimi_light_map',
          paired_diffuse_rel_path: 'AmberHeadDiffuse.dds',
          width: 2048,
          height: 2048,
          skin_coverage_pct: 0,
          has_backup: false,
          recommended: false,
          mask_preview_data_url: null,
        },
      ],
    });
    vi.mocked(commands.glossySkinApply).mockResolvedValue({
      applied: 2,
      skipped: 0,
      failed: 0,
      errors: [],
      warnings: [],
    });

    render(
      <BulkModStudioModal
        targets={[{ gameId: 'gi-1', folderPath: 'C:/mods/Amber', folderName: 'Amber' }]}
        onClose={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: 'Sakura Hair V3' }));
    fireEvent.click(screen.getByRole('button', { name: /glossy_skin\.bulk_apply_all/ }));

    await waitFor(() => {
      expect(commands.glossySkinApply).toHaveBeenCalledWith(
        'gi-1',
        'C:/mods/Amber',
        expect.arrayContaining(['AmberBodyLightMap.dds', 'AmberHeadLightMap.dds']),
        expect.objectContaining({
          preset: 'custom',
          red_intensity: 205,
          blue_sharpness: 112,
          skin_highlight_intensity: 70,
          skin_highlight_tone: 'warm_gold',
          stocking_sheer: 50,
          stocking_target: 'leg_skin',
        }),
      );
    });
  });
});
