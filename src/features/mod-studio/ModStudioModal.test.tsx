import { describe, expect, it, vi, beforeEach } from 'vitest';
import { render, screen, fireEvent, waitFor } from '@testing-library/react';
import { ModStudioModal } from './ModStudioModal';
import { BUILT_IN_RECIPES, exportRecipesJson, importRecipesJson } from './components/presetStorage';
import { commands } from '@/shared/api/tauri/bindings';
import { open as openDialog } from '@tauri-apps/plugin-dialog';

vi.mock('@tauri-apps/plugin-dialog', () => ({
  open: vi.fn(),
}));

vi.mock('@/shared/ui/keybind', () => ({
  AdvancedKeybindModal: ({
    isOpen,
    onApply,
    onClose,
  }: {
    isOpen: boolean;
    onApply: (k: string) => void;
    onClose: () => void;
  }) =>
    isOpen ? (
      <div data-testid="mock-advanced-keybind-modal">
        <button type="button" onClick={() => onApply('6')}>
          mock-apply-conflict
        </button>
        <button type="button" onClick={() => onApply('ctrl alt k')}>
          mock-apply-valid
        </button>
        <button type="button" onClick={() => onApply('alt 8')}>
          mock-apply-back
        </button>
        <button type="button" onClick={onClose}>
          mock-close-keybind
        </button>
      </div>
    ) : null,
}));

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, params?: Record<string, unknown>) =>
      params ? `${key}:${JSON.stringify(params)}` : key,
  }),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    glossySkinPreview: vi.fn(),
    glossySkinPreviewLightmaps: vi.fn().mockResolvedValue({}),
    glossySkinApply: vi.fn(),
    glossySkinRevert: vi.fn(),
    glossyDetectMaterialClusters: vi.fn().mockResolvedValue({
      width: 64,
      height: 64,
      clusters: [
        {
          id: 0,
          label: 'skin',
          coverage_pct: 40,
          swatch_hex: '#e8b89a',
          mean_l: 0.8,
          mean_c: 0.06,
          mean_h: 0.9,
        },
      ],
      preview_data_url: 'data:image/png;base64,iVBORw0KGgo=',
    }),
    glossyPickUvCluster: vi.fn().mockResolvedValue({
      coverage_pct: 25,
      swatch_hex: '#3b82f6',
      preview_data_url: 'data:image/png;base64,iVBORw0KGgo=',
      seed_u: 0.5,
      seed_v: 0.5,
      tolerance: 0.14,
    }),
    glossyExtractHairPalette: vi.fn().mockResolvedValue({
      base_hex: '#f8b0ca',
      shadow_hex: '#7e3658',
      highlight_hex: '#fff0dc',
      tip_hex: '#7482ec',
      suggested_gradient_mix: 64,
      suggested_contrast: 15,
      sampled_pixels: 4096,
    }),
    downloadMod3dFaceAssetsCmd: vi.fn().mockResolvedValue(true),
    importMod3dFaceFromFrameDumpCmd: vi.fn().mockResolvedValue({
      imported_files: 2,
      character_name: 'Amber',
    }),
    bodyShapeStatus: vi.fn().mockResolvedValue(null),
    bodyShapePreview: vi.fn(),
    bodyShapePreviewMeshes: vi.fn().mockResolvedValue([]),
    bodyShapeApply: vi.fn(),
    bodyShapeRevert: vi.fn(),
    getModPreferences: vi.fn().mockResolvedValue({
      variables: [],
      key_cycles: [],
      has_user_ini: false,
      user_ini_path: null,
      disable_binding: null,
      unpersisted_count: 0,
      has_orig_backup: false,
      has_stash: false,
      has_live_mirror: false,
    }),
    saveModPreferencesToIniCmd: vi.fn().mockResolvedValue(1),
    enableModIniPersistCmd: vi.fn().mockResolvedValue({
      updated_files: 1,
      updated_vars: 1,
      skipped_files: [],
      frame_reset_skipped: [],
    }),
    restoreModIniOrigBackupsCmd: vi.fn().mockResolvedValue(1),
    readModIniDocuments: vi.fn().mockResolvedValue([]),
    writeModIni: vi.fn().mockResolvedValue({}),
    textureToolsPreviewBatch: vi.fn().mockResolvedValue({
      max_dimension: 2048,
      total_found: 0,
      actionable_count: 0,
      skipped_count: 0,
      entries: [],
    }),
    textureToolsInspectBackups: vi.fn().mockResolvedValue({ file_count: 0, total_bytes: 0 }),
    textureToolsExecuteBatch: vi
      .fn()
      .mockResolvedValue({ completed: 0, skipped: 0, failed: 0, cancelled: false, errors: [] }),
    textureToolsRestoreBackups: vi.fn().mockResolvedValue(0),
    inspectModProfileCmd: vi.fn().mockResolvedValue(null),
    studioVariantsList: vi.fn().mockResolvedValue({
      cycle_key: 'ctrl alt v',
      cycle_back: 'ctrl alt shift v',
      variants: [],
    }),
    studioVariantUpsert: vi.fn().mockResolvedValue({
      manifest: {
        cycle_key: 'ctrl alt v',
        cycle_back: 'ctrl alt shift v',
        variants: [],
      },
      warning: null,
    }),
    studioVariantDelete: vi.fn().mockResolvedValue({
      manifest: {
        cycle_key: 'ctrl alt v',
        cycle_back: 'ctrl alt shift v',
        variants: [],
      },
      warning: null,
    }),
    studioVariantSetHotkeys: vi.fn().mockResolvedValue({
      manifest: {
        cycle_key: 'ctrl alt v',
        cycle_back: 'ctrl alt shift v',
        variants: [],
      },
      warning: null,
    }),
  },
}));

vi.mock('@/shared/ui/toast', () => ({
  toast: {
    success: vi.fn(),
    error: vi.fn(),
    info: vi.fn(),
  },
}));

vi.mock('@/features/mod-3d-viewer/@x/mod-studio', () => ({
  LiveMod3dViewport: ({
    config,
    inspectMode,
    compareOriginal,
    overrideToggleVars,
    onToggleInspectMode,
    onToggleCompareOriginal,
    onLightingPresetChange,
    onPickMesh,
  }: {
    config?: { preset?: string };
    inspectMode?: boolean;
    compareOriginal?: boolean;
    overrideToggleVars?: Record<string, number> | null;
    onToggleInspectMode?: () => void;
    onToggleCompareOriginal?: () => void;
    onLightingPresetChange?: (preset: string) => void;
    onPickMesh?: (hit: {
      id: string;
      label: string;
      lightMapRelPath: string | null;
      diffuseRelPath: string | null;
      vertexBufferRelPath: string | null;
      uv?: { u: number; v: number } | null;
    }) => void;
  }) => (
    <div
      data-testid="live-3d-viewport"
      data-preset={config?.preset ?? ''}
      data-inspect-mode={inspectMode ? 'true' : 'false'}
      data-compare-original={compareOriginal ? 'true' : 'false'}
      data-override-vars={overrideToggleVars ? JSON.stringify(overrideToggleVars) : ''}
    >
      {onToggleInspectMode && (
        <button type="button" onClick={onToggleInspectMode}>
          glossy_skin.inspect_mode
        </button>
      )}
      {onToggleCompareOriginal && (
        <button type="button" onClick={onToggleCompareOriginal}>
          glossy_skin.peek_original
        </button>
      )}
      {onLightingPresetChange && (
        <button type="button" onClick={() => onLightingPresetChange('sunset')}>
          preview:studio3d.preset_sunset
        </button>
      )}
      {inspectMode && onPickMesh && (
        <>
          <button
            type="button"
            data-testid="mock-pick-hair"
            onClick={() =>
              onPickMesh({
                id: 'AmberHead',
                label: 'Amber Hair',
                lightMapRelPath: 'AmberHeadLightMap.dds',
                diffuseRelPath: 'AmberHeadDiffuse.dds',
                vertexBufferRelPath: null,
              })
            }
          >
            Pick Hair
          </button>
          <button
            type="button"
            data-testid="mock-pick-body-uv"
            onClick={() =>
              onPickMesh({
                id: 'AmberBody',
                label: 'Amber Body',
                lightMapRelPath: 'AmberBodyLightMap.dds',
                diffuseRelPath: 'AmberBodyDiffuse.dds',
                vertexBufferRelPath: null,
                uv: { u: 0.42, v: 0.68 },
              })
            }
          >
            Pick Body UV
          </button>
        </>
      )}
    </div>
  ),
  LIGHTING_PRESET_IDS: ['studio', 'outdoor', 'sunset', 'night'],
  invalidateMod3dSceneCache: vi.fn(),
  loadPersistedLightingConfig: () => ({ preset: 'studio', glossyMaterials: true }),
  resolveGameShaderProfileId: () => 'gimi',
}));

describe('ModStudioModal', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('selects Lv 5 with Pores finish, expands Files & Mask, and applies', async () => {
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
          rel_path: 'LaumaBodyBLightMap.dds',
          target_kind: 'gimi_light_map',
          paired_diffuse_rel_path: 'LaumaBodyBDiffuse.dds',
          width: 2048,
          height: 2048,
          skin_coverage_pct: 32.4,
          has_backup: false,
          recommended: true,
          mask_preview_data_url: 'data:image/png;base64,iVBORw0KGgo=',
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
      <ModStudioModal
        open
        gameId="gi-1"
        folderPath="C:/mods/Lauma"
        folderName="Lauma"
        onClose={vi.fn()}
        onMutated={onMutated}
      />,
    );

    await waitFor(() => {
      expect(screen.getByText('glossy_skin.active_normal')).toBeTruthy();
    });

    expect(screen.getByText('LaumaBodyBLightMap')).toBeTruthy();
    expect(screen.getByRole('button', { name: 'glossy_skin.media_card_3d' })).toBeTruthy();
    fireEvent.click(screen.getByText('LaumaBodyBLightMap'));
    expect(screen.getByText('LaumaBodyBLightMap.dds')).toBeTruthy();
    expect(screen.getByText('glossy_skin.mask_preview_legend')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.media_card_3d' }));
    expect(screen.getByTestId('live-3d-viewport')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: /glossy_skin\.tab_skin/ }));
    fireEvent.click(screen.getByRole('button', { name: 'Lv 5' }));
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.finish_pores' }));
    fireEvent.click(screen.getByRole('button', { name: /glossy_skin\.apply/ }));

    await waitFor(() => {
      expect(commands.glossySkinApply).toHaveBeenCalledWith(
        'gi-1',
        'C:/mods/Lauma',
        ['LaumaBodyBLightMap.dds'],
        expect.objectContaining({
          preset: 'level_5',
          scope: 'auto_skin',
          preserve_shadows: true,
          grainy: false,
          black_edge_suppression: 'auto_high',
          skin_texture_overlay: true,
          skin_tan_amount: 0,
          skin_tan_undertone: 'warm',
          red_intensity: 224,
          blue_sharpness: 120,
        }),
      );
      expect(onMutated).toHaveBeenCalledTimes(1);
    });
    expect(await screen.findByText('glossy_skin.success_apply_title')).toBeTruthy();
  });

  it('supports Tan-only mode when Glossy is Off and slider > 0', async () => {
    vi.mocked(commands.glossySkinPreview).mockResolvedValue({
      game_type: 0,
      supported: true,
      unsupported_reason: null,
      has_any_backup: false,
      has_own_face_diffuse: false,
      auto_face_available: true,
      auto_face_source: 'Sibling Mod',
      auto_face_hash: 'deadbeef',
      active_state: null,
      entries: [
        {
          rel_path: 'AmberBodyLightMap.dds',
          target_kind: 'gimi_light_map',
          paired_diffuse_rel_path: 'AmberBodyDiffuse.dds',
          width: 2048,
          height: 2048,
          skin_coverage_pct: 24.0,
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

    render(
      <ModStudioModal
        open
        gameId="gi-1"
        folderPath="C:/mods/Amber"
        folderName="Amber"
        onClose={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByText('glossy_skin.active_normal')).toBeTruthy();
    });

    fireEvent.click(screen.getByRole('button', { name: /glossy_skin\.tab_skin/ }));
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.levels.off' }));
    fireEvent.change(screen.getByRole('slider', { name: 'glossy_skin.skin_tan' }), {
      target: { value: '80' },
    });
    expect(screen.getByText('glossy_skin.auto_sync_face')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: /glossy_skin\.apply_tan/ }));

    await waitFor(() => {
      expect(commands.glossySkinApply).toHaveBeenCalledWith(
        'gi-1',
        'C:/mods/Amber',
        ['AmberBodyLightMap.dds'],
        expect.objectContaining({
          preset: 'none',
          skin_tan_amount: 80,
          skin_tan_undertone: 'warm',
          auto_sync_face: true,
        }),
      );
    });
  });

  it('reverts when Glossy is Off and Skin Tan is 0%', async () => {
    vi.mocked(commands.glossySkinPreview).mockResolvedValue({
      game_type: 3,
      supported: true,
      unsupported_reason: null,
      has_any_backup: true,
      has_own_face_diffuse: true,
      auto_face_available: false,
      auto_face_source: null,
      auto_face_hash: null,
      active_state: {
        preset: 'level_4',
        grainy: true,
        red_intensity: 0,
        blue_sharpness: 220,
        black_edge_suppression: 'auto_high',
        skin_texture_overlay: false,
        skin_tan_amount: 0,
        skin_tan_undertone: 'warm',
      },
      entries: [
        {
          rel_path: 'HeroBodyMaterialMap.dds',
          target_kind: 'zzmi_material_map',
          paired_diffuse_rel_path: 'HeroBodyDiffuse.dds',
          width: 2048,
          height: 2048,
          skin_coverage_pct: 25.0,
          has_backup: true,
          recommended: true,
          mask_preview_data_url: null,
        },
      ],
    });
    vi.mocked(commands.glossySkinRevert).mockResolvedValue({
      restored: 1,
      failed: 0,
      errors: [],
    });

    render(
      <ModStudioModal
        open
        gameId="zzz-1"
        folderPath="C:/mods/Hero"
        folderName="Hero"
        onClose={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getAllByText('Lv 4').length).toBeGreaterThanOrEqual(1);
    });

    fireEvent.click(screen.getByRole('button', { name: /glossy_skin\.tab_skin/ }));
    expect(screen.getAllByText('Lv 4').length).toBeGreaterThanOrEqual(2);
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.levels.off' }));
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.restore_normal' }));

    await waitFor(() => {
      expect(commands.glossySkinRevert).toHaveBeenCalledWith('zzz-1', 'C:/mods/Hero');
    });
  });

  it('uses R and B channels for SRMI mods', async () => {
    vi.mocked(commands.glossySkinPreview).mockResolvedValue({
      game_type: 1,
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
          rel_path: 'KafkaBodyLightMap.dds',
          target_kind: 'srmi_light_map',
          paired_diffuse_rel_path: 'KafkaBodyDiffuse.dds',
          width: 2048,
          height: 2048,
          skin_coverage_pct: 18.5,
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

    render(
      <ModStudioModal
        open
        gameId="hsr-1"
        folderPath="C:/mods/Kafka"
        folderName="Kafka"
        onClose={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByText('KafkaBodyLightMap')).toBeTruthy();
    });

    fireEvent.click(screen.getByRole('button', { name: /glossy_skin\.apply/ }));

    await waitFor(() => {
      expect(commands.glossySkinApply).toHaveBeenCalledWith(
        'hsr-1',
        'C:/mods/Kafka',
        ['KafkaBodyLightMap.dds'],
        expect.objectContaining({
          preset: 'level_3',
          red_intensity: 190,
          blue_sharpness: 90,
        }),
      );
    });
  });

  it('shows 1-click Download Face button when mod lacks face assets', async () => {
    vi.mocked(commands.glossySkinPreview).mockResolvedValue({
      game_type: 0,
      supported: true,
      unsupported_reason: null,
      has_any_backup: false,
      has_own_face_diffuse: false,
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
          skin_coverage_pct: 24.0,
          has_backup: false,
          recommended: true,
          mask_preview_data_url: null,
        },
      ],
    });
    vi.mocked(commands.downloadMod3dFaceAssetsCmd).mockResolvedValue(true);

    const onMutated = vi.fn();
    render(
      <ModStudioModal
        open
        gameId="gi-1"
        folderPath="C:/mods/Amber"
        folderName="Amber"
        onClose={vi.fn()}
        onMutated={onMutated}
      />,
    );

    const skinTab = await screen.findByRole('button', { name: /glossy_skin\.tab_skin/ });
    fireEvent.click(skinTab);
    const buttons = await screen.findAllByRole('button', { name: 'glossy_skin.download_face' });
    expect(buttons.length).toBeGreaterThanOrEqual(2);
    fireEvent.click(buttons[0]!);

    await waitFor(() => {
      expect(commands.downloadMod3dFaceAssetsCmd).toHaveBeenCalledWith('gi-1', 'C:/mods/Amber');
      expect(onMutated).toHaveBeenCalledTimes(1);
    });
  });

  it('switches to Wet & Cloth and Recolor tabs and applies Material Studio FX', async () => {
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
          rel_path: 'LaumaBodyBLightMap.dds',
          target_kind: 'gimi_light_map',
          paired_diffuse_rel_path: 'LaumaBodyBDiffuse.dds',
          width: 2048,
          height: 2048,
          skin_coverage_pct: 32.4,
          has_backup: false,
          recommended: true,
          mask_preview_data_url: 'data:image/png;base64,iVBORw0KGgo=',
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

    render(
      <ModStudioModal
        open
        gameId="gi-1"
        folderPath="C:/mods/Lauma"
        folderName="Lauma"
        onClose={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByText('glossy_skin.active_normal')).toBeTruthy();
    });

    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.tab_wet_cloth' }));
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.wet_sweaty' }));
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.outfit_latex' }));
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.cluster_detect' }));

    await waitFor(() => {
      expect(commands.glossyDetectMaterialClusters).toHaveBeenCalledWith(
        'gi-1',
        'C:/mods/Lauma',
        'LaumaBodyBLightMap.dds',
        4,
        null,
      );
    });

    fireEvent.click(screen.getByRole('button', { name: /glossy_skin\.cluster_skin/ }));
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.tab_recolor' }));
    fireEvent.click(screen.getByRole('checkbox', { name: 'glossy_skin.recolor_target_hair' }));
    fireEvent.click(screen.getByRole('checkbox', { name: 'glossy_skin.recolor_target_outfit' }));
    fireEvent.click(screen.getByRole('button', { name: /glossy_skin\.apply_both/ }));

    await waitFor(() => {
      expect(commands.glossySkinApply).toHaveBeenCalledWith(
        'gi-1',
        'C:/mods/Lauma',
        ['LaumaBodyBLightMap.dds'],
        expect.objectContaining({
          outfit_finish: 'latex',
          selected_cluster_ids: [0],
          cluster_k: 4,
          wet_fx: expect.objectContaining({ preset: 'sweaty' }),
          recolor: expect.objectContaining({ target: 'hair', preset: 'blue' }),
          recolor_layers: expect.arrayContaining([
            expect.objectContaining({ target: 'hair', preset: 'blue' }),
            expect.objectContaining({ target: 'outfit', preset: 'black' }),
          ]),
        }),
      );
    });
  });

  it('disables Apply when Custom UV has no seed and exposes footer Restore Normal when backup exists', async () => {
    vi.mocked(commands.glossySkinPreview).mockResolvedValue({
      game_type: 0,
      supported: true,
      unsupported_reason: null,
      has_any_backup: true,
      has_own_face_diffuse: true,
      auto_face_available: false,
      auto_face_source: null,
      auto_face_hash: null,
      active_state: {
        preset: 'level_3',
        grainy: false,
        red_intensity: 190,
        blue_sharpness: 90,
      },
      entries: [
        {
          rel_path: 'LaumaBodyBLightMap.dds',
          target_kind: 'gimi_light_map',
          paired_diffuse_rel_path: 'LaumaBodyBDiffuse.dds',
          width: 2048,
          height: 2048,
          skin_coverage_pct: 32.4,
          has_backup: true,
          recommended: true,
          mask_preview_data_url: 'data:image/png;base64,iVBORw0KGgo=',
        },
      ],
    });
    vi.mocked(commands.glossySkinRevert).mockResolvedValue({
      restored: 1,
      failed: 0,
      errors: [],
    });

    render(
      <ModStudioModal
        open
        gameId="gi-1"
        folderPath="C:/mods/Lauma"
        folderName="Lauma"
        onClose={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'glossy_skin.restore_normal' })).toBeTruthy();
    });

    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.tab_recolor' }));
    fireEvent.click(screen.getByRole('checkbox', { name: 'glossy_skin.recolor_target_custom_uv' }));
    expect(screen.getByText('glossy_skin.uv_pick_required')).toBeTruthy();
    const applyBtn = screen.getByRole('button', { name: /glossy_skin\.apply/ });
    expect((applyBtn as HTMLButtonElement).disabled).toBe(true);

    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.restore_normal' }));
    await waitFor(() => {
      expect(commands.glossySkinRevert).toHaveBeenCalledWith('gi-1', 'C:/mods/Lauma');
    });
  });

  it('opens Body Shape tab, auto-enables 3D preview, hides DDS Apply footer, and applies/reverts mesh', async () => {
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
      entries: [],
    });
    vi.mocked(commands.bodyShapePreview).mockResolvedValue({
      game_type: 0,
      supported: true,
      unsupported_reason: null,
      has_any_backup: true,
      active_state: null,
      entries: [
        {
          rel_path: 'AmberPosition.buf',
          paired_blend_rel_path: 'AmberBlend.buf',
          paired_ib_rel_path: 'AmberBody.ib',
          paired_ib_rel_paths: ['AmberBody.ib', 'AmberDress.ib'],
          vertex_count: 12000,
          stride: 40,
          has_backup: true,
          recommended: true,
          regions: {
            detected_mode: 'bone_guided',
            chest_bones: [0, 1],
            waist_bones: [77],
            hips_bones: [24],
            thigh_bones: [50, 73],
          },
        },
      ],
    });
    vi.mocked(commands.bodyShapeApply).mockResolvedValue({
      applied: 1,
      skipped: 0,
      failed: 0,
      errors: [],
      warnings: [],
    });
    vi.mocked(commands.bodyShapeRevert).mockResolvedValue({
      restored: 1,
      failed: 0,
      errors: [],
    });

    render(
      <ModStudioModal
        open
        gameId="gi-1"
        folderPath="C:/mods/Amber"
        folderName="Amber"
        onClose={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'glossy_skin.tab_body_shape' })).toBeTruthy();
    });

    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.tab_body_shape' }));

    await waitFor(() => {
      expect(screen.getByTestId('live-3d-viewport')).toBeTruthy();
      expect(screen.getByText('glossy_skin.body_mode_bone')).toBeTruthy();
      expect(screen.getByText('AmberPosition.buf')).toBeTruthy();
    });

    // DDS Apply footer button must not appear while on Body Shape tab.
    expect(screen.queryByRole('button', { name: /^glossy_skin\.apply:/ })).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.body_preset_hourglass' }));
    fireEvent.click(screen.getByRole('button', { name: /glossy_skin\.body_apply/ }));

    await waitFor(() => {
      expect(commands.bodyShapeApply).toHaveBeenCalledWith(
        'gi-1',
        'C:/mods/Amber',
        ['AmberPosition.buf'],
        expect.objectContaining({
          chest: 25,
          waist_belly: -22,
          hips: 28,
          thighs: 22,
          anti_clip_conform: true,
          recompute_normals: true,
        }),
      );
    });

    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.body_restore_mesh' }));
    await waitFor(() => {
      expect(commands.bodyShapeRevert).toHaveBeenCalledWith('gi-1', 'C:/mods/Amber');
    });
  });

  it('exports and re-imports custom studio recipes JSON with validation and dedupe', () => {
    window.localStorage.clear();
    const exported = exportRecipesJson([
      ...BUILT_IN_RECIPES,
      {
        ...BUILT_IN_RECIPES[0]!,
        id: 'custom-1',
        name: 'My Exported Recipe',
        builtIn: false,
      },
    ]);
    const parsed = JSON.parse(exported) as {
      version: number;
      recipes: { name: string; bodyShape?: { chest: number } }[];
    };
    expect(parsed.version).toBe(2);
    expect(parsed.recipes).toHaveLength(1);

    // Ensure v2 Full Look bundle preserves and clamps bodyShape fields safely.
    const v2Bundle = JSON.stringify({
      version: 2,
      recipes: [
        {
          ...BUILT_IN_RECIPES[0]!,
          id: 'custom-v2',
          name: 'Full Look V2',
          bodyShape: { chest: 150, waist_belly: -20, hips: 30, thighs: 25 },
        },
      ],
    });
    const v2Imported = importRecipesJson(v2Bundle);
    expect(v2Imported.imported).toBe(1);
    const savedV2 = v2Imported.recipes.find((r) => r.name === 'Full Look V2');
    expect(savedV2?.bodyShape?.chest).toBe(120);
    expect(savedV2?.bodyShape?.waist_belly).toBe(-20);

    const first = importRecipesJson(exported);
    expect(first.imported).toBe(1);
    expect(first.recipes.some((r) => r.name === 'My Exported Recipe')).toBe(true);

    // Duplicate import is deduplicated cleanly.
    const second = importRecipesJson(exported);
    expect(second.imported).toBe(0);
  });

  it('supports Undo/Redo and Snapshot A/B plus eager Body Shape header pill', async () => {
    vi.mocked(commands.bodyShapeStatus).mockResolvedValue({
      chest: 20,
      waist_belly: 0,
      hips: 0,
      thighs: 0,
    });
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
          rel_path: 'HeroBodyLightMap.dds',
          target_kind: 'gimi_light_map',
          paired_diffuse_rel_path: 'HeroBodyDiffuse.dds',
          width: 2048,
          height: 2048,
          skin_coverage_pct: 30,
          has_backup: false,
          recommended: true,
          mask_preview_data_url: null,
        },
      ],
    });

    render(
      <ModStudioModal
        open
        gameId="gi-1"
        folderPath="C:/mods/Hero"
        folderName="Hero"
        onClose={vi.fn()}
      />,
    );

    // Eager Body Shape pill appears on open without switching tabs.
    await waitFor(() => {
      expect(screen.getAllByText('glossy_skin.tab_body_shape').length).toBeGreaterThanOrEqual(2);
    });

    // Switch to Skin tab, save Lv 3 in Slot A via Compare popover, switch to Lv 5, undo -> Lv 3, redo -> Lv 5, load Slot A -> Lv 3.
    fireEvent.click(screen.getByRole('button', { name: /glossy_skin\.tab_skin/ }));
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.compare_menu' }));
    const saveBtns = screen.getAllByRole('button', { name: 'glossy_skin.compare_save_slot' });
    fireEvent.click(saveBtns[0]!);
    expect(screen.getAllByText('Lv 3').length).toBeGreaterThanOrEqual(2);
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.compare_menu' }));
    fireEvent.click(screen.getByRole('button', { name: 'Lv 5' }));
    expect(screen.getByRole('button', { name: /glossy_skin\.apply/ }).textContent).toContain(
      'Lv 5',
    );

    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.undo' }));
    expect(screen.getByRole('button', { name: /glossy_skin\.apply/ }).textContent).toContain(
      'Lv 3',
    );

    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.redo' }));
    expect(screen.getByRole('button', { name: /glossy_skin\.apply/ }).textContent).toContain(
      'Lv 5',
    );

    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.compare_menu' }));
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.compare_load_slot' }));
    expect(screen.getByRole('button', { name: /glossy_skin\.apply/ }).textContent).toContain(
      'Lv 3',
    );
  });

  it('auto-checks AmberHeadLightMap when switching Recolor target to Hair', async () => {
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
          width: 4096,
          height: 2048,
          skin_coverage_pct: 24.0,
          has_backup: false,
          recommended: true,
          mask_preview_data_url: 'data:image/png;base64,iVBORw0KGgo=',
        },
        {
          rel_path: 'AmberHeadLightMap.dds',
          target_kind: 'gimi_light_map',
          paired_diffuse_rel_path: 'AmberHeadDiffuse.dds',
          width: 2048,
          height: 2048,
          skin_coverage_pct: 0.0,
          has_backup: false,
          recommended: false,
          mask_preview_data_url: 'data:image/png;base64,iVBORw0KGgo=',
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
      <ModStudioModal
        open
        gameId="gi-1"
        folderPath="C:/mods/Amber"
        folderName="AmberBunnyGirl"
        onClose={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByText('AmberHeadLightMap')).toBeTruthy();
    });

    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.tab_recolor' }));
    fireEvent.click(screen.getByRole('checkbox', { name: 'glossy_skin.recolor_target_hair' }));
    fireEvent.click(screen.getByRole('button', { name: /glossy_skin\.apply/ }));

    await waitFor(() => {
      expect(commands.glossySkinApply).toHaveBeenCalledTimes(1);
    });
    const call = vi.mocked(commands.glossySkinApply).mock.calls[0];
    expect(call).toBeDefined();
    expect(call?.[2]).toEqual(
      expect.arrayContaining(['AmberBodyLightMap.dds', 'AmberHeadLightMap.dds']),
    );
    expect(call?.[3]?.recolor?.target).toBe('hair');
  });

  it('loads Parts & Keys tab, saves default toggle, records keybind, and blocks conflicts', async () => {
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
      entries: [],
    });
    vi.mocked(commands.getModPreferences).mockResolvedValue({
      variables: [
        {
          var_name: '$jacket',
          display_label: 'Jacket',
          current_value: '1',
          default_value: '1',
          control_kind: 'toggle',
          allowed_options: [],
          key_binding: '7',
          raw_user_ini_key: null,
          is_dirty_in_user_ini: false,
          is_persisted: true,
          can_auto_persist: false,
          frame_reset_detected: false,
          ini_rel_path: 'Amber.ini',
        },
      ],
      key_cycles: [
        {
          section_name: 'KeySwapJacket',
          display_label: 'Jacket Swap',
          key: '7',
          back: null,
          binding_type: 'cycle',
          is_disable_binding: false,
          value_summary: '0 / 1',
          is_condition_met: true,
        },
        {
          section_name: 'KeySwapHair',
          display_label: 'Hair Swap',
          key: '6',
          back: null,
          binding_type: 'cycle',
          is_disable_binding: false,
          value_summary: '0 / 1',
          is_condition_met: true,
        },
      ],
      has_user_ini: false,
      user_ini_path: null,
      disable_binding: null,
      unpersisted_count: 0,
      has_orig_backup: true,
      has_stash: false,
      has_live_mirror: false,
    });
    vi.mocked(commands.readModIniDocuments).mockResolvedValue([
      {
        filename: 'Amber.ini',
        document: {
          file_path: 'C:/mods/Amber/Amber.ini',
          raw_lines: ['[KeySwapJacket]', 'key = 7', 'type = cycle'],
          variables: [],
          key_bindings: [],
          had_bom: false,
          encoding: 'Utf8',
          newline_style: 'Lf',
          line_terminators: [],
          source_hash: 'hash-123',
          mode: 'Structured',
        },
      },
    ]);

    render(
      <ModStudioModal
        open
        gameId="gi-1"
        folderPath="C:/mods/Amber"
        folderName="AmberBunnyGirl"
        onClose={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'glossy_skin.tab_parts_keys' })).toBeTruthy();
    });
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.tab_parts_keys' }));

    await waitFor(() => {
      expect(screen.getByText('Jacket')).toBeTruthy();
    });

    // Toggle Jacket OFF via Eye icon and save default to INI.
    fireEvent.click(
      screen.getByRole('button', { name: 'glossy_skin.parts_hide_part:{"name":"Jacket"}' }),
    );
    fireEvent.click(
      screen.getByRole('button', { name: 'glossy_skin.parts_save_defaults_count:{"count":1}' }),
    );
    await waitFor(() => {
      expect(commands.saveModPreferencesToIniCmd).toHaveBeenCalledWith('gi-1', 'C:/mods/Amber', [
        { key: '$jacket', value: '0' },
      ]);
    });

    // Record conflicting key ('6' used by Hair Swap) via AdvancedKeybindModal -> writeModIni must NOT be called.
    const recordButtons = screen.getAllByRole('button', { name: 'glossy_skin.parts_record_key' });
    fireEvent.click(recordButtons[0]!);
    fireEvent.click(screen.getByRole('button', { name: 'mock-apply-conflict' }));
    expect(commands.writeModIni).not.toHaveBeenCalled();

    // Record valid non-conflicting combo (Ctrl+Alt+K) -> writes cleanly.
    fireEvent.click(recordButtons[0]!);
    fireEvent.click(screen.getByRole('button', { name: 'mock-apply-valid' }));
    await waitFor(() => {
      expect(commands.writeModIni).toHaveBeenCalledWith(
        'gi-1',
        'C:/mods/Amber',
        'Amber.ini',
        'hash-123',
        [{ line_idx: 1, content: 'key = ctrl alt k' }],
      );
    });
  });

  it('opens Fix & Tools Mod Doctor, optimizes 4K textures to 2K, and restores all backups', async () => {
    vi.mocked(commands.glossySkinPreview).mockResolvedValue({
      game_type: 0,
      supported: true,
      unsupported_reason: null,
      has_any_backup: true,
      has_own_face_diffuse: true,
      auto_face_available: false,
      auto_face_source: null,
      auto_face_hash: null,
      active_state: null,
      entries: [],
    });
    vi.mocked(commands.glossySkinRevert).mockResolvedValue({
      restored: 1,
      failed: 0,
      errors: [],
    });
    vi.mocked(commands.textureToolsPreviewBatch).mockResolvedValue({
      max_dimension: 2048,
      total_found: 2,
      actionable_count: 1,
      skipped_count: 1,
      est_saved_vram_bytes: 16 * 1024 * 1024,
      entries: [],
    });
    vi.mocked(commands.textureToolsInspectBackups).mockResolvedValue({
      file_count: 1,
      total_bytes: 4096,
    });
    vi.mocked(commands.textureToolsExecuteBatch).mockResolvedValue({
      completed: 1,
      skipped: 1,
      failed: 0,
      cancelled: false,
      errors: [],
    });
    vi.mocked(commands.textureToolsRestoreBackups).mockResolvedValue(1);

    render(
      <ModStudioModal
        open
        gameId="gi-1"
        folderPath="C:/mods/Amber"
        folderName="AmberBunnyGirl"
        onClose={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'glossy_skin.tab_fix_tools' })).toBeTruthy();
    });
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.tab_fix_tools' }));

    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'glossy_skin.doctor_optimize_2k' })).toBeTruthy();
    });
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.doctor_optimize_2k' }));
    await waitFor(() => {
      expect(commands.textureToolsExecuteBatch).toHaveBeenCalledTimes(1);
    });

    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.doctor_restore_all' }));
    await waitFor(() => {
      expect(commands.glossySkinRevert).toHaveBeenCalledWith('gi-1', 'C:/mods/Amber');
      expect(commands.textureToolsRestoreBackups).toHaveBeenCalledWith('gi-1', 'C:/mods/Amber');
    });
  });

  it('routes 3D Inspect clicks to Hair Recolor, previews Eye drafts live, and rebinds back key', async () => {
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
          rel_path: 'AmberHeadLightMap.dds',
          target_kind: 'gimi_light_map',
          paired_diffuse_rel_path: 'AmberHeadDiffuse.dds',
          width: 2048,
          height: 2048,
          skin_coverage_pct: 0.0,
          has_backup: false,
          recommended: false,
          mask_preview_data_url: 'data:image/png;base64,iVBORw0KGgo=',
        },
      ],
    });
    vi.mocked(commands.getModPreferences).mockResolvedValue({
      variables: [
        {
          var_name: '$Jacket',
          display_label: 'Jacket',
          current_value: '1',
          default_value: '1',
          control_kind: 'toggle',
          allowed_options: [],
          key_binding: '7',
          raw_user_ini_key: null,
          is_dirty_in_user_ini: false,
          is_persisted: true,
          can_auto_persist: false,
          frame_reset_detected: false,
          ini_rel_path: 'Amber.ini',
        },
      ],
      key_cycles: [
        {
          section_name: 'KeySwapJacket',
          display_label: 'Jacket Swap',
          key: '7',
          back: 'alt 7',
          binding_type: 'cycle',
          is_disable_binding: false,
          value_summary: '0 / 1',
          is_condition_met: true,
        },
      ],
      has_user_ini: false,
      user_ini_path: null,
      disable_binding: null,
      unpersisted_count: 0,
      has_orig_backup: true,
      has_stash: false,
      has_live_mirror: false,
    });
    vi.mocked(commands.readModIniDocuments).mockResolvedValue([
      {
        filename: 'Amber.ini',
        document: {
          file_path: 'C:/mods/Amber/Amber.ini',
          raw_lines: ['[KeySwapJacket]', 'key = 7', 'back = alt 7', 'type = cycle'],
          variables: [],
          key_bindings: [],
          had_bom: false,
          encoding: 'Utf8',
          newline_style: 'Lf',
          line_terminators: [],
          source_hash: 'hash-456',
          mode: 'Structured',
        },
      },
    ]);

    render(
      <ModStudioModal
        open
        gameId="gi-1"
        folderPath="C:/mods/Amber"
        folderName="AmberBunnyGirl"
        onClose={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByTestId('live-3d-viewport')).toBeTruthy();
    });

    // 3D preview is ON by default; enable Inspect Mode, click Hair mesh -> jumps to Recolor tab with Hair selected.
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.inspect_mode' }));
    fireEvent.click(screen.getByTestId('mock-pick-hair'));

    await waitFor(() => {
      expect(
        screen
          .getByRole('button', { name: 'glossy_skin.tab_recolor' })
          .getAttribute('aria-expanded'),
      ).toBe('true');
    });

    // Switch to Parts & Keys, toggle Eye draft -> live overrideToggleVars passed to 3D viewport.
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.tab_parts_keys' }));
    await waitFor(() => {
      expect(screen.getByText('Jacket')).toBeTruthy();
    });
    fireEvent.click(
      screen.getByRole('button', { name: 'glossy_skin.parts_hide_part:{"name":"Jacket"}' }),
    );
    expect(screen.getByTestId('live-3d-viewport').getAttribute('data-override-vars')).toBe(
      JSON.stringify({ $jacket: 0 }),
    );

    // Record back key ('← alt 7') via AdvancedKeybindModal -> writes 'back = alt 8'.
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.parts_record_back' }));
    fireEvent.click(screen.getByRole('button', { name: 'mock-apply-back' }));

    await waitFor(() => {
      expect(commands.writeModIni).toHaveBeenCalledWith(
        'gi-1',
        'C:/mods/Amber',
        'Amber.ini',
        'hash-456',
        [{ line_idx: 2, content: 'back = alt 8' }],
      );
    });
  });

  it('supports lighting preset switch, Space original peek, unified Undo with Body Shape, and unsaved close guard', async () => {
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
      entries: [],
    });
    vi.mocked(commands.bodyShapePreview).mockResolvedValue({
      game_type: 0,
      supported: true,
      unsupported_reason: null,
      has_any_backup: false,
      active_state: null,
      entries: [
        {
          rel_path: 'AmberPosition.buf',
          paired_blend_rel_path: 'AmberBlend.buf',
          paired_ib_rel_path: 'AmberBody.ib',
          paired_ib_rel_paths: ['AmberBody.ib'],
          vertex_count: 1000,
          stride: 40,
          has_backup: false,
          recommended: true,
          regions: {
            detected_mode: 'bone_guided',
            chest_bones: [0, 1],
            waist_bones: [77],
            hips_bones: [24],
            thigh_bones: [50, 73],
          },
        },
      ],
    });
    vi.mocked(commands.getModPreferences).mockResolvedValue({
      variables: [
        {
          var_name: '$Jacket',
          display_label: 'Jacket',
          current_value: '1',
          default_value: '1',
          control_kind: 'toggle',
          allowed_options: [],
          key_binding: '7',
          raw_user_ini_key: null,
          is_dirty_in_user_ini: false,
          is_persisted: true,
          can_auto_persist: false,
          frame_reset_detected: false,
          ini_rel_path: 'Amber.ini',
        },
      ],
      key_cycles: [],
      has_user_ini: false,
      user_ini_path: null,
      disable_binding: null,
      unpersisted_count: 0,
      has_orig_backup: false,
      has_stash: false,
      has_live_mirror: false,
    });

    const onClose = vi.fn();
    render(
      <ModStudioModal
        open
        gameId="gi-1"
        folderPath="C:/mods/Amber"
        folderName="Amber"
        onClose={onClose}
      />,
    );

    const vp = await screen.findByTestId('live-3d-viewport');
    expect(vp.getAttribute('data-preset')).toBe('studio');
    fireEvent.click(screen.getByRole('button', { name: 'preview:studio3d.preset_sunset' }));
    expect(vp.getAttribute('data-preset')).toBe('sunset');

    // Space toggles Original peek cleanly.
    fireEvent.keyDown(window, { key: ' ' });
    expect(vp.getAttribute('data-compare-original')).toBe('true');
    fireEvent.keyDown(window, { key: ' ' });
    expect(vp.getAttribute('data-compare-original')).toBe('false');

    // Body Shape Hourglass -> Ctrl+Z undoes chest slider back to 0.
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.tab_body_shape' }));
    await waitFor(() => {
      expect(
        screen.getByRole('button', { name: 'glossy_skin.body_preset_hourglass' }),
      ).toBeTruthy();
    });
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.body_preset_hourglass' }));
    expect(
      (screen.getByRole('slider', { name: 'glossy_skin.body_chest' }) as HTMLInputElement).value,
    ).toBe('25');
    fireEvent.keyDown(window, { key: 'z', ctrlKey: true });
    expect(
      (screen.getByRole('slider', { name: 'glossy_skin.body_chest' }) as HTMLInputElement).value,
    ).toBe('0');

    // Dirty Parts & Keys toggle triggers unsaved confirmation instead of immediate close.
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.tab_parts_keys' }));
    await waitFor(() => {
      expect(screen.getByText('Jacket')).toBeTruthy();
    });
    fireEvent.click(
      screen.getByRole('button', { name: 'glossy_skin.parts_hide_part:{"name":"Jacket"}' }),
    );
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.back_btn' }));
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.getByText('glossy_skin.unsaved_changes_hint:{"count":1}')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.discard_changes' }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('adds a variant from VariantsSidebar and keeps single-open accordion behavior', async () => {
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
          skin_coverage_pct: 24.0,
          has_backup: false,
          recommended: true,
          mask_preview_data_url: null,
        },
      ],
    });
    vi.mocked(commands.studioVariantUpsert).mockResolvedValue({
      manifest: {
        cycle_key: 'ctrl alt v',
        cycle_back: 'ctrl alt shift v',
        variants: [
          {
            id: 'v_1234',
            name: 'Wet Summer',
            glossy_params: {
              preset: 'level_3',
              scope: 'auto_skin',
              preserve_shadows: true,
              grainy: false,
              grain_spread: 0,
              generate_mipmaps: false,
              black_edge_suppression: 'auto_high',
              skin_texture_overlay: false,
              skin_tan_amount: 0,
              skin_tan_undertone: 'warm',
              skin_contour_amount: 0,
              preserve_blush: true,
              subtle_face_gloss: false,
              auto_sync_face: false,
              red_intensity: 190,
              blue_sharpness: 90,
              variant_mode: false,
              variant_hotkey: null,
              wet_fx: { preset: 'off', density: 0, streak: 0, wet_clothes: false },
              outfit_finish: 'off',
              stocking_tint_hex: null,
              stocking_sheer: 0,
              recolor: { target: 'off', preset: 'custom', target_hex: '#000000', strength: 0 },
              recolor_layers: [],
              cluster_k: 4,
              selected_cluster_ids: [],
              custom_uv_seed: null,
            },
            body_params: null,
            target_paths: ['AmberBodyLightMap.dds'],
            body_paths: [],
            styled_files: {},
          },
        ],
      },
      warning: null,
    });

    const onClose = vi.fn();
    render(
      <ModStudioModal
        open
        gameId="gi-1"
        folderPath="C:/mods/Amber"
        folderName="Amber"
        onClose={onClose}
      />,
    );

    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'glossy_skin.variant_add' })).toBeTruthy();
    });

    // Single-open accordion: opening Skin closes Presets (looks).
    const looksTab = screen.getByRole('button', { name: 'glossy_skin.tab_looks' });
    const skinTab = screen.getByRole('button', { name: /glossy_skin\.tab_skin/ });
    expect(looksTab.getAttribute('aria-expanded')).toBe('true');
    expect(skinTab.getAttribute('aria-expanded')).toBe('false');
    fireEvent.click(skinTab);
    expect(looksTab.getAttribute('aria-expanded')).toBe('false');
    expect(skinTab.getAttribute('aria-expanded')).toBe('true');

    // Add variant from VariantsSidebar.
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.variant_add' }));
    const nameInput = screen.getByPlaceholderText('glossy_skin.variant_name_placeholder');
    fireEvent.change(nameInput, { target: { value: 'Wet Summer' } });
    fireEvent.click(screen.getByRole('button', { name: 'actions.save' }));

    await waitFor(() => {
      expect(commands.studioVariantUpsert).toHaveBeenCalledWith(
        'gi-1',
        'C:/mods/Amber',
        expect.objectContaining({
          id: null,
          name: 'Wet Summer',
          target_paths: ['AmberBodyLightMap.dds'],
        }),
      );
      expect(screen.getByText('Wet Summer')).toBeTruthy();
    });

    // Dirty Skin slider triggers Escape AND Back unsaved warning (regression: no duplicate Escape bypass).
    fireEvent.click(screen.getByRole('button', { name: 'Lv 5' }));
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.getByText('glossy_skin.unsaved_changes_hint:{"count":1}')).toBeTruthy();

    // While editing a saved variant, Body Shape tab keeps footer Save Variant visible.
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.tab_body_shape' }));
    expect(screen.getByRole('button', { name: 'glossy_skin.save_variant_cta' })).toBeTruthy();
    expect(screen.queryByRole('button', { name: /glossy_skin\.body_apply/ })).toBeNull();
  });

  it('does not mark hotkeys dirty when manifest cycle keys are empty, ignores Space on buttons, and undoes only the latest domain', async () => {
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
          skin_coverage_pct: 24.0,
          has_backup: false,
          recommended: true,
          mask_preview_data_url: null,
        },
      ],
    });
    vi.mocked(commands.studioVariantsList).mockResolvedValue({
      cycle_key: '',
      cycle_back: '',
      variants: [],
    });
    vi.mocked(commands.bodyShapePreview).mockResolvedValue({
      game_type: 0,
      supported: true,
      unsupported_reason: null,
      has_any_backup: false,
      active_state: null,
      entries: [
        {
          rel_path: 'AmberPosition.buf',
          paired_blend_rel_path: 'AmberBlend.buf',
          paired_ib_rel_path: 'AmberBody.ib',
          paired_ib_rel_paths: ['AmberBody.ib'],
          vertex_count: 1000,
          stride: 40,
          has_backup: false,
          recommended: true,
          regions: {
            detected_mode: 'bone_guided',
            chest_bones: [0],
            waist_bones: [1],
            hips_bones: [2],
            thigh_bones: [3],
          },
        },
      ],
    });

    render(
      <ModStudioModal
        open
        gameId="gi-1"
        folderPath="C:/mods/Amber"
        folderName="Amber"
        onClose={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'glossy_skin.variant_add' })).toBeTruthy();
    });

    // Empty manifest keys default cleanly without showing a dirty Save button in the sidebar.
    expect(screen.queryByRole('button', { name: 'actions.save' })).toBeNull();

    // Pressing Space while focused on a button must not toggle compareOriginal.
    const skinTab = screen.getByRole('button', { name: /glossy_skin\.tab_skin/ });
    const viewport = screen.getByTestId('live-3d-viewport');
    expect(viewport.getAttribute('data-compare-original')).toBe('false');
    fireEvent.keyDown(skinTab, { key: ' ' });
    expect(viewport.getAttribute('data-compare-original')).toBe('false');

    // Change studio level (Lv 5), then change body preset (Hourglass); Ctrl+Z should undo ONLY body first.
    fireEvent.click(skinTab);
    fireEvent.click(screen.getByRole('button', { name: 'Lv 5' }));
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.tab_body_shape' }));
    await waitFor(() => {
      expect(
        screen.getByRole('button', { name: 'glossy_skin.body_preset_hourglass' }),
      ).toBeTruthy();
    });
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.body_preset_hourglass' }));

    fireEvent.keyDown(window, { key: 'z', ctrlKey: true });
    // Studio Lv 5 change remains intact while body history popped.
    expect(screen.getByRole('button', { name: /Lv 5/ })).toBeTruthy();
  });

  it('applies Body Shape from footer even when Skin/Material is Off and resets chest multiplier on preset click', async () => {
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
          skin_coverage_pct: 24.0,
          has_backup: false,
          recommended: true,
          mask_preview_data_url: null,
        },
      ],
    });
    vi.mocked(commands.bodyShapePreview).mockResolvedValue({
      game_type: 0,
      supported: true,
      unsupported_reason: null,
      has_any_backup: false,
      active_state: null,
      entries: [
        {
          rel_path: 'AmberPosition.buf',
          paired_blend_rel_path: 'AmberBlend.buf',
          paired_ib_rel_path: 'AmberBody.ib',
          paired_ib_rel_paths: ['AmberBody.ib'],
          vertex_count: 1000,
          stride: 40,
          has_backup: false,
          recommended: true,
          regions: {
            detected_mode: 'bone_guided',
            chest_bones: [0, 1],
            waist_bones: [2],
            hips_bones: [3],
            thigh_bones: [4, 5],
          },
        },
      ],
    });
    vi.mocked(commands.bodyShapeApply).mockResolvedValue({
      applied: 1,
      skipped: 0,
      failed: 0,
      errors: [],
      warnings: [],
    });

    render(
      <ModStudioModal
        open
        gameId="gi-1"
        folderPath="C:/mods/Amber"
        folderName="Amber"
        onClose={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByRole('button', { name: /glossy_skin\.tab_skin/ })).toBeTruthy();
    });

    // Turn Skin Gloss Off so studio.isRestoreNormal is true.
    fireEvent.click(screen.getByRole('button', { name: /glossy_skin\.tab_skin/ }));
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.levels.off' }));

    // Open Body Shape tab, toggle 4x, then click standard preset Voluptuous — must reset multiplier to 1x!
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.tab_body_shape' }));
    await waitFor(() => {
      expect(screen.getByRole('button', { name: '4×' })).toBeTruthy();
    });
    fireEvent.click(screen.getByRole('button', { name: '4×' }));
    expect(screen.getByRole('button', { name: '4×' }).getAttribute('aria-pressed')).toBe('true');
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.body_preset_voluptuous' }));
    expect(screen.getByRole('button', { name: '1×' }).getAttribute('aria-pressed')).toBe('true');

    // Footer primary button must be enabled and apply Body Shape instead of reverting glossy skin!
    const footerBtn = screen.getByRole('button', { name: /glossy_skin\.body_apply/ });
    expect((footerBtn as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(footerBtn);
    await waitFor(() => {
      expect(commands.bodyShapeApply).toHaveBeenCalledWith(
        'gi-1',
        'C:/mods/Amber',
        ['AmberPosition.buf'],
        expect.objectContaining({ chest: 50, chest_multiplier: 1 }),
      );
    });
  });

  it('wires 5-point HairFlow hair recolor (Match Image, Ombre, Sheen, Accessories, Tonal Stops) end-to-end to glossySkinApply', async () => {
    vi.mocked(commands.glossySkinPreview).mockResolvedValue({
      game_type: 0,
      supported: true,
      unsupported_reason: null,
      has_any_backup: false,
      has_own_face_diffuse: false,
      auto_face_available: false,
      auto_face_source: null,
      auto_face_hash: null,
      face_hash_conflicts: [],
      has_zzmi_slotfix: false,
      has_unmatched_normal_map: false,
      active_state: null,
      entries: [
        {
          rel_path: 'AmberHeadLightMap.dds',
          target_kind: 'gimi_light_map',
          paired_diffuse_rel_path: 'AmberHeadDiffuse.dds',
          width: 1024,
          height: 1024,
          skin_coverage_pct: 0,
          has_backup: false,
          recommended: false,
          mask_preview_data_url: null,
        },
        {
          rel_path: 'AmberBodyLightMap.dds',
          target_kind: 'gimi_light_map',
          paired_diffuse_rel_path: 'AmberBodyDiffuse.dds',
          width: 1024,
          height: 1024,
          skin_coverage_pct: 42,
          has_backup: false,
          recommended: true,
          mask_preview_data_url: null,
        },
      ],
    });
    vi.mocked(openDialog).mockResolvedValue('C:/ref/sakura_hair.png');
    vi.mocked(commands.glossySkinApply).mockResolvedValue({
      applied: 1,
      skipped: 0,
      failed: 0,
      errors: [],
      warnings: [],
    });

    render(
      <ModStudioModal
        open
        gameId="gi-1"
        folderPath="C:/mods/Amber"
        folderName="Amber"
        onClose={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByRole('button', { name: /glossy_skin\.tab_recolor/ })).toBeTruthy();
    });

    fireEvent.click(screen.getByRole('button', { name: /glossy_skin\.tab_recolor/ }));
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.recolor_hair_match_image' }));

    await waitFor(() => {
      expect(commands.glossyExtractHairPalette).toHaveBeenCalledWith('C:/ref/sakura_hair.png');
    });

    // Hair card auto-activates with Silk sheen, Ombre enabled, and extracted tonal stops!
    await waitFor(() => {
      expect(
        screen.getByRole('button', { name: 'glossy_skin.recolor_hair_sheen_glossy' }),
      ).toBeTruthy();
    });
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.recolor_hair_sheen_glossy' }));

    const applyBtn = screen.getByRole('button', { name: /glossy_skin\.apply/ });
    fireEvent.click(applyBtn);

    await waitFor(() => {
      expect(commands.glossySkinApply).toHaveBeenCalledWith(
        'gi-1',
        'C:/mods/Amber',
        expect.arrayContaining(['AmberHeadLightMap.dds']),
        expect.objectContaining({
          recolor_layers: expect.arrayContaining([
            expect.objectContaining({
              target: 'hair',
              preset: 'custom',
              target_hex: '#f8b0ca',
              shadow_hex: '#7e3658',
              highlight_hex: '#fff0dc',
              tip_hex: '#7482ec',
              gradient_mix: 64,
              strand_contrast: 15,
              hair_sheen: 'glossy',
              exclude_hair_accessories: true,
            }),
          ]),
        }),
      );
    });
  });

  it('renders all 20 built-in recolor presets (Ink..Matcha) and applies Ink + Sunset defaults', async () => {
    vi.mocked(commands.glossySkinPreview).mockResolvedValue({
      game_type: 0,
      supported: true,
      unsupported_reason: null,
      has_any_backup: false,
      has_own_face_diffuse: false,
      auto_face_available: false,
      auto_face_source: null,
      auto_face_hash: null,
      face_hash_conflicts: [],
      has_zzmi_slotfix: false,
      has_unmatched_normal_map: false,
      active_state: null,
      entries: [
        {
          rel_path: 'AmberHeadLightMap.dds',
          target_kind: 'gimi_light_map',
          paired_diffuse_rel_path: 'AmberHeadDiffuse.dds',
          width: 1024,
          height: 1024,
          skin_coverage_pct: 0,
          has_backup: false,
          recommended: false,
          mask_preview_data_url: null,
        },
        {
          rel_path: 'AmberBodyLightMap.dds',
          target_kind: 'gimi_light_map',
          paired_diffuse_rel_path: 'AmberBodyDiffuse.dds',
          width: 1024,
          height: 1024,
          skin_coverage_pct: 42,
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

    render(
      <ModStudioModal
        open
        gameId="gi-1"
        folderPath="C:/mods/Amber"
        folderName="Amber"
        onClose={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByRole('button', { name: /glossy_skin\.tab_recolor/ })).toBeTruthy();
    });

    fireEvent.click(screen.getByRole('button', { name: /glossy_skin\.tab_recolor/ }));
    fireEvent.click(screen.getByRole('checkbox', { name: 'glossy_skin.recolor_target_hair' }));

    for (const id of [
      'ink',
      'silver',
      'sakura',
      'violet',
      'chestnut',
      'honey',
      'ocean',
      'lavender',
      'crimson',
      'midnight',
      'emerald',
      'platinum',
      'copper',
      'mint',
      'rose_gold',
      'ash_gray',
      'sunset',
      'frost',
      'burgundy',
      'matcha',
    ]) {
      expect(screen.getByRole('button', { name: `glossy_skin.recolor_color_${id}` })).toBeTruthy();
    }

    // Select Ink -> sets silk sheen & +10 strand contrast, shows tagline
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.recolor_color_ink' }));
    expect(screen.getByText(/glossy_skin\.recolor_desc_ink/)).toBeTruthy();

    // Select Sunset -> activates 72% ombre + tip_hex + silk sheen, then Apply
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.recolor_color_sunset' }));
    expect(screen.getByText(/glossy_skin\.recolor_desc_sunset/)).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: /glossy_skin\.apply/ }));
    await waitFor(() => {
      expect(commands.glossySkinApply).toHaveBeenCalledWith(
        'gi-1',
        'C:/mods/Amber',
        expect.arrayContaining(['AmberHeadLightMap.dds']),
        expect.objectContaining({
          recolor_layers: expect.arrayContaining([
            expect.objectContaining({
              target: 'hair',
              preset: 'sunset',
              target_hex: '#ea763e',
              tip_hex: '#dc5c82',
              gradient_mix: 72,
              strand_contrast: 5,
              hair_sheen: 'silk',
            }),
          ]),
        }),
      );
    });
  });

  it('renders ModProfile header badge and 3D Inspect 3-action contextual bar (Exclude + Inspect Texture)', async () => {
    vi.mocked(commands.glossySkinPreview).mockResolvedValue({
      game_type: 0,
      supported: true,
      unsupported_reason: null,
      has_any_backup: false,
      has_own_face_diffuse: true,
      auto_face_available: false,
      auto_face_source: null,
      auto_face_hash: null,
      face_hash_conflicts: [],
      has_zzmi_slotfix: false,
      has_unmatched_normal_map: false,
      active_state: null,
      mod_profile: {
        fingerprint: 'fp-amber-01',
        packaging: 'single_mod',
        shader_convention: 'gimi_orfix_swapped',
        body_archetype: 'full_with_hair',
        has_orfix: true,
        has_srgb_lightmap_mismatch: true,
        ambiguous_texture_count: 1,
        diagnostic_badges: ['GIMI ORFix Swapped', '1 sRGB LM', '1 Ambiguous'],
      },
      entries: [
        {
          rel_path: 'AmberBodyLightMap.dds',
          target_kind: 'gimi_light_map',
          paired_diffuse_rel_path: 'AmberBodyDiffuse.dds',
          width: 2048,
          height: 2048,
          skin_coverage_pct: 36.0,
          has_backup: false,
          recommended: true,
          mask_preview_data_url: 'data:image/png;base64,iVBORw0KGgo=',
        },
      ],
    });
    vi.mocked(commands.glossyPickUvCluster).mockResolvedValue({
      coverage_pct: 18,
      swatch_hex: '#3b82f6',
      preview_data_url: 'data:image/png;base64,iVBORw0KGgo=',
      seed_u: 0.42,
      seed_v: 0.68,
      tolerance: 0.14,
    });
    vi.mocked(commands.glossySkinApply).mockResolvedValue({
      applied: 1,
      skipped: 0,
      failed: 0,
      errors: [],
      warnings: [],
    });

    render(
      <ModStudioModal
        open
        gameId="gi-1"
        folderPath="C:/mods/Amber"
        folderName="Amber"
        onClose={vi.fn()}
      />,
    );

    const profilePill = await screen.findByText('GIMI ORFix Swapped');
    const profileTitle = profilePill.closest('[title]')?.getAttribute('title') ?? '';
    expect(profileTitle).toContain('glossy_skin.profile_srgb_hint');
    expect(profileTitle).toContain('glossy_skin.profile_ambiguous_hint');

    // Toggle 3D Inspect mode and pick body UV
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.inspect_mode' }));
    fireEvent.click(screen.getByTestId('mock-pick-body-uv'));

    // Floating 3-action contextual bar appears
    expect(
      screen.getByRole('button', { name: 'glossy_skin.inspect_action_select_uv' }),
    ).toBeTruthy();
    const excludeBtn = screen.getByRole('button', {
      name: 'glossy_skin.inspect_action_exclude_uv',
    });
    expect(
      screen.getByRole('button', { name: 'glossy_skin.inspect_action_open_texture' }),
    ).toBeTruthy();

    // Clicking Exclude dispatches UV pick and queues an exclude_mode custom_uv layer
    fireEvent.click(excludeBtn);
    await waitFor(() => {
      expect(commands.glossyPickUvCluster).toHaveBeenCalledWith(
        'gi-1',
        'C:/mods/Amber',
        'AmberBodyLightMap.dds',
        0.42,
        0.68,
        expect.any(Number),
      );
    });

    fireEvent.click(screen.getByRole('button', { name: /glossy_skin\.apply/ }));
    await waitFor(() => {
      expect(commands.glossySkinApply).toHaveBeenCalledWith(
        'gi-1',
        'C:/mods/Amber',
        ['AmberBodyLightMap.dds'],
        expect.objectContaining({
          recolor_layers: expect.arrayContaining([
            expect.objectContaining({
              target: 'custom_uv',
              exclude_mode: true,
              custom_uv_seed: expect.objectContaining({ u: 0.42, v: 0.68 }),
            }),
          ]),
        }),
      );
    });
  });

  it('displays V2 ModProfile evidence tags and Ambiguous warning inside Health tab', async () => {
    vi.mocked(commands.glossySkinPreview).mockResolvedValue({
      game_type: 0,
      supported: true,
      unsupported_reason: null,
      has_any_backup: false,
      has_own_face_diffuse: true,
      auto_face_available: false,
      auto_face_source: null,
      auto_face_hash: null,
      face_hash_conflicts: [],
      has_zzmi_slotfix: false,
      has_unmatched_normal_map: false,
      active_state: null,
      mod_profile: {
        fingerprint: 'fp-v2-health',
        packaging: 'single_mod',
        shader_convention: 'gimi_classic',
        body_archetype: 'weapon_attached',
        has_orfix: false,
        has_srgb_lightmap_mismatch: false,
        ambiguous_texture_count: 1,
        diagnostic_badges: ['GIMI Classic', '1 Ambiguous'],
      },
      entries: [],
    });
    vi.mocked(commands.inspectModProfileCmd).mockResolvedValue({
      fingerprint: 'fp-v2-health',
      game_type: 0,
      packaging: 'single_mod',
      shader_convention: 'gimi_classic',
      body_archetype: 'weapon_attached',
      up_axis: 'y',
      has_orfix: false,
      has_slotfix: false,
      has_draw_type_guards: false,
      has_lod_duplicates: false,
      has_empty_default_swapvar: false,
      has_resource_underscore_typo: false,
      own_face_diffuse_rel: null,
      channel_map: {
        r: 'specular_intensity',
        g: 'ambient_occlusion',
        b: 'specular_sharpness',
        a: 'material_id',
        zzmi_mat_r_is_cutout: false,
      },
      skin_baseline: null,
      variant_groups: [{ id: 'root', texture_rels: ['mystery_blob.dds'], vb0_rels: [] }],
      diagnostic_badges: ['GIMI Classic', '1 Ambiguous'],
      warnings: [],
      textures: [
        {
          rel_path: 'mystery_blob.dds',
          role: 'unknown',
          confidence: 'ambiguous',
          dxgi_format: 98,
          fourcc: 'DX10',
          is_srgb: false,
          width: 512,
          height: 512,
          bound_slot: null,
          paired_diffuse_rel: null,
          paired_diffuse_rels: [],
          paired_lightmap_rel: null,
          paired_normal_rel: null,
          paired_metal_rel: null,
          paired_transparency_rel: null,
          has_srgb_mismatch_warning: false,
          score_margin: 0,
          evidence_reasons: ['margin:0.0<15'],
          variant_group: 'root',
        },
      ],
    });

    render(
      <ModStudioModal
        open
        gameId="gi-1"
        folderPath="C:/mods/Mystery"
        folderName="Mystery"
        onClose={vi.fn()}
      />,
    );

    const healthBtn = await screen.findByRole('button', { name: /glossy_skin\.tab_fix_tools/ });
    fireEvent.click(healthBtn);

    await waitFor(() => {
      expect(commands.inspectModProfileCmd).toHaveBeenCalledWith('gi-1', 'C:/mods/Mystery');
      expect(screen.getByText(/glossy_skin\.profile_ambiguous_hint/)).toBeTruthy();
      expect(screen.getByText('mystery_blob.dds')).toBeTruthy();
      expect(screen.getByText('margin:0.0<15')).toBeTruthy();
    });
  });

  it('forwards V3 Skin Highlight and Bare-Leg Stocking Target controls to glossySkinApply', async () => {
    vi.mocked(commands.glossySkinPreview).mockResolvedValue({
      game_type: 0,
      supported: true,
      unsupported_reason: null,
      has_any_backup: false,
      has_own_face_diffuse: true,
      auto_face_available: false,
      auto_face_source: null,
      auto_face_hash: null,
      face_hash_conflicts: [],
      has_zzmi_slotfix: false,
      has_unmatched_normal_map: false,
      active_state: null,
      entries: [
        {
          rel_path: 'ClorindeBodyLightMap.dds',
          target_kind: 'gimi_light_map',
          paired_diffuse_rel_path: 'ClorindeBodyDiffuse.dds',
          width: 1024,
          height: 1024,
          skin_coverage_pct: 32,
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

    render(
      <ModStudioModal
        open
        gameId="gi-1"
        folderPath="C:/mods/Clorinde"
        folderName="Clorinde"
        onClose={vi.fn()}
      />,
    );

    const skinBtn = await screen.findByRole('button', { name: /glossy_skin\.tab_skin/ });
    fireEvent.click(skinBtn);
    const hlSlider = await screen.findByLabelText('glossy_skin.skin_highlight');
    fireEvent.change(hlSlider, { target: { value: '75' } });
    fireEvent.click(
      screen.getByRole('button', { name: 'glossy_skin.skin_highlight_tone_warm_gold' }),
    );

    fireEvent.click(screen.getByRole('button', { name: /glossy_skin\.tab_wet_cloth/ }));
    const stockingToggle = await screen.findByRole('button', {
      name: 'glossy_skin.outfit_off',
      pressed: false,
    });
    fireEvent.click(stockingToggle);
    const bareLegsBtn = await screen.findByRole('button', {
      name: 'glossy_skin.stocking_target_leg_skin',
    });
    fireEvent.click(bareLegsBtn);

    fireEvent.click(screen.getByRole('button', { name: /glossy_skin\.apply/ }));
    await waitFor(() => {
      expect(commands.glossySkinApply).toHaveBeenCalledWith(
        'gi-1',
        'C:/mods/Clorinde',
        ['ClorindeBodyLightMap.dds'],
        expect.objectContaining({
          skin_highlight_intensity: 75,
          skin_highlight_tone: 'warm_gold',
          stocking_sheer: 55,
          stocking_target: 'leg_skin',
        }),
      );
    });
  });
});
