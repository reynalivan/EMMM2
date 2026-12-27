import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { commands } from '@/shared/api/tauri/bindings';
import { ModStudioModal } from './ModStudioModal';

vi.mock('@tauri-apps/plugin-dialog', () => ({
  open: vi.fn(),
}));

vi.mock('@/shared/ui/keybind', () => ({
  AdvancedKeybindModal: () => null,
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
    glossyDetectMaterialClusters: vi.fn(),
    glossyPickUvCluster: vi.fn(),
    glossyExtractHairPalette: vi.fn(),
    downloadMod3dFaceAssetsCmd: vi.fn().mockResolvedValue(true),
    importMod3dFaceFromFrameDumpCmd: vi.fn(),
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
    enableModIniPersistCmd: vi.fn(),
    restoreModIniOrigBackupsCmd: vi.fn(),
    readModIniDocuments: vi.fn().mockResolvedValue([]),
    writeModIni: vi.fn(),
    textureToolsPreviewBatch: vi.fn().mockResolvedValue({
      max_dimension: 2048,
      total_found: 0,
      actionable_count: 0,
      skipped_count: 0,
      entries: [],
    }),
    textureToolsInspectBackups: vi.fn().mockResolvedValue({ file_count: 0, total_bytes: 0 }),
    textureToolsExecuteBatch: vi.fn(),
    textureToolsRestoreBackups: vi.fn(),
    inspectModProfileCmd: vi.fn().mockResolvedValue(null),
    studioVariantsList: vi.fn().mockResolvedValue({
      cycle_key: 'ctrl alt v',
      cycle_back: 'ctrl alt shift v',
      variants: [],
    }),
    studioVariantUpsert: vi.fn(),
    studioVariantDelete: vi.fn(),
    studioVariantSetHotkeys: vi.fn(),
    previewAutoVariant: vi.fn(),
    applyAutoVariant: vi.fn().mockResolvedValue(undefined),
    removeAutoVariant: vi.fn().mockResolvedValue(true),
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

vi.mock('@/features/mod-3d-viewer/@x/mod-studio', () => ({
  LiveMod3dViewport: ({
    inspectMode,
    onToggleInspectMode,
    onPickMesh,
  }: {
    inspectMode?: boolean;
    onToggleInspectMode?: () => void;
    onPickMesh?: (hit: {
      id: string;
      label: string;
      lightMapRelPath: string | null;
      diffuseRelPath: string | null;
      vertexBufferRelPath: string | null;
      uv?: { u: number; v: number } | null;
    }) => void;
  }) => (
    <div data-testid="live-3d-viewport">
      {onToggleInspectMode && (
        <button type="button" onClick={onToggleInspectMode}>
          toggle-inspect
        </button>
      )}
      {inspectMode && onPickMesh && (
        <>
          <button
            type="button"
            data-testid="pick-uv-1"
            onClick={() =>
              onPickMesh({
                id: 'Mesh1',
                label: 'Part 1',
                lightMapRelPath: null,
                diffuseRelPath: 'AmberBodyDiffuse.dds',
                vertexBufferRelPath: null,
                uv: { u: 0.2, v: 0.3 },
              })
            }
          >
            Pick UV 1
          </button>
          <button
            type="button"
            data-testid="pick-uv-2"
            onClick={() =>
              onPickMesh({
                id: 'Mesh2',
                label: 'Part 2',
                lightMapRelPath: 'AmberBodyLightMap.dds',
                diffuseRelPath: 'AmberBodyDiffuse.dds',
                vertexBufferRelPath: null,
                uv: { u: 0.8, v: 0.7 },
              })
            }
          >
            Pick UV 2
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

const BASE_PREVIEW = {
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
      target_kind: 'gimi_light_map' as const,
      paired_diffuse_rel_path: 'AmberBodyDiffuse.dds',
      width: 2048,
      height: 2048,
      skin_coverage_pct: 32,
      has_backup: false,
      recommended: true,
      mask_preview_data_url: 'data:image/png;base64,iVBORw0KGgo=',
    },
    {
      rel_path: 'AmberExtraLightMap.dds',
      target_kind: 'gimi_light_map' as const,
      paired_diffuse_rel_path: 'AmberExtraDiffuse.dds',
      width: 1024,
      height: 1024,
      skin_coverage_pct: 12,
      has_backup: false,
      recommended: false,
      mask_preview_data_url: 'data:image/png;base64,iVBORw0KGgo=',
    },
  ],
};

const BASE_BODY_PLAN = {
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
        detected_mode: 'bone_guided' as const,
        chest_bones: [0],
        waist_bones: [1],
        hips_bones: [2],
        thigh_bones: [3],
      },
    },
  ],
};

describe('ModStudioModal regressions', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(commands.glossySkinPreview).mockResolvedValue(BASE_PREVIEW);
    vi.mocked(commands.bodyShapePreview).mockResolvedValue(BASE_BODY_PLAN);
  });

  it('isolates multi-layer Custom UV tolerance re-picks and enforces per-layer seed guard', async () => {
    vi.mocked(commands.glossyPickUvCluster).mockImplementation(
      async (_g, _f, _p, u, v, tolerance) => ({
        coverage_pct: 20,
        swatch_hex: '#a855f7',
        preview_data_url: 'data:image/png;base64,iVBORw0KGgo=',
        seed_u: u,
        seed_v: v,
        tolerance: tolerance ?? 0.14,
      }),
    );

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
      expect(screen.getByRole('button', { name: 'glossy_skin.tab_recolor' })).toBeTruthy();
    });

    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.tab_recolor' }));
    fireEvent.click(screen.getByRole('checkbox', { name: 'glossy_skin.recolor_target_custom_uv' }));
    fireEvent.click(screen.getByRole('button', { name: 'toggle-inspect' }));

    // Pick UV 1 via paired_diffuse_rel_path fallback!
    fireEvent.click(screen.getByTestId('pick-uv-1'));
    await waitFor(() => {
      expect(commands.glossyPickUvCluster).toHaveBeenCalledWith(
        'gi-1',
        'C:/mods/Amber',
        'AmberBodyLightMap.dds',
        0.2,
        0.3,
        0.14,
      );
    });

    // Add Layer 2 -> Apply MUST be disabled because Layer 2 has no seed yet!
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.recolor_add_uv_layer' }));
    const applyBtn = screen.getByRole('button', {
      name: /glossy_skin\.apply/,
    }) as HTMLButtonElement;
    expect(applyBtn.disabled).toBe(true);

    // Pick UV 2 for Layer 2
    fireEvent.click(screen.getByTestId('pick-uv-2'));
    await waitFor(() => {
      expect(commands.glossyPickUvCluster).toHaveBeenCalledWith(
        'gi-1',
        'C:/mods/Amber',
        'AmberBodyLightMap.dds',
        0.8,
        0.7,
        0.14,
      );
    });
    expect(applyBtn.disabled).toBe(false);

    // Adjust UV tolerance while Layer 2 is active -> MUST re-pick Layer 2's (0.8, 0.7), NOT Layer 1's (0.2, 0.3)!
    vi.mocked(commands.glossyPickUvCluster).mockClear();
    const tolSlider = screen.getByRole('slider', { name: /glossy_skin\.uv_tolerance/ });
    fireEvent.change(tolSlider, { target: { value: '0.24' } });

    await waitFor(
      () => {
        expect(commands.glossyPickUvCluster).toHaveBeenCalledWith(
          'gi-1',
          'C:/mods/Amber',
          'AmberBodyLightMap.dds',
          0.8,
          0.7,
          0.24,
        );
      },
      { timeout: 1000 },
    );

    // Switch back to Layer 1 -> tolerance slider syncs back to 0.14 and does NOT re-pick Layer 2
    fireEvent.click(screen.getByRole('button', { name: /recolor_uv_layer_label:\{"index":1\}/ }));
    expect((tolSlider as HTMLInputElement).value).toBe('0.14');
  });

  it('awaits bodyShape.ensureLoaded on variant save and restores per-variant target_paths on select', async () => {
    const savedVariant = {
      id: 'v-body',
      name: 'Beach Variant',
      glossy_params: {
        preset: 'level_4' as const,
        scope: 'auto_skin' as const,
        preserve_shadows: true,
        grainy: true,
        red_intensity: 210,
        blue_sharpness: 105,
        grain_spread: 24,
        generate_mipmaps: true,
      },
      body_params: {
        chest: 25,
        waist_belly: -22,
        hips: 28,
        thighs: 22,
        anti_clip_conform: true,
        recompute_normals: true,
        variant_mode: false,
        variant_hotkey: 'ctrl alt b',
        extreme_mode: false,
        chest_multiplier: 1,
        chest_jiggle: 0,
      },
      target_paths: ['AmberExtraLightMap.dds'],
      body_paths: ['AmberPosition.buf'],
      styled_files: {},
    };
    vi.mocked(commands.studioVariantUpsert).mockResolvedValue({
      manifest: {
        cycle_key: 'ctrl alt v',
        cycle_back: 'ctrl alt shift v',
        variants: [savedVariant],
      },
      warning: null,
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
      expect(screen.getByRole('button', { name: /Beach Hourglass/ })).toBeTruthy();
    });

    // Apply Beach Hourglass recipe (sets bodyShape params without ever opening Body Shape tab!)
    // Make bodyShapePreview resolve slightly after click so selectedPaths is still empty when Save is clicked.
    let resolveBodyPlan!: (val: typeof BASE_BODY_PLAN) => void;
    vi.mocked(commands.bodyShapePreview).mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveBodyPlan = resolve;
        }),
    );

    fireEvent.click(screen.getByRole('button', { name: /Beach Hourglass/ }));
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.variant_add' }));
    const input = screen.getByPlaceholderText('glossy_skin.variant_name_placeholder');
    fireEvent.change(input, { target: { value: 'Beach Variant' } });
    fireEvent.click(screen.getByRole('button', { name: 'actions.save' }));

    await act(async () => {
      resolveBodyPlan(BASE_BODY_PLAN);
      await Promise.resolve();
    });

    await waitFor(() => {
      expect(commands.studioVariantUpsert).toHaveBeenCalledWith(
        'gi-1',
        'C:/mods/Amber',
        expect.objectContaining({
          name: 'Beach Variant',
          body_paths: ['AmberPosition.buf'],
        }),
      );
    });

    // Selecting saved variant restores its saved target_paths ('AmberExtraLightMap.dds')
    fireEvent.click(screen.getByRole('button', { name: /Beach Variant/ }));
    const extraToggle = screen.getByRole('button', { name: 'AmberExtraLightMap.dds' });
    expect(extraToggle.getAttribute('aria-pressed')).toBe('true');
  });

  it('preserves variantDirty on failed apply, blocks bodyShapeApply on material failure, and fires single mutation event on combined apply', async () => {
    const onClose = vi.fn();
    const onMutated = vi.fn();
    const dispatchedEvents: Event[] = [];
    const listener = (e: Event) => dispatchedEvents.push(e);
    window.addEventListener('emmm:glossy-skin-mutated', listener);

    try {
      vi.mocked(commands.glossySkinApply).mockResolvedValueOnce({
        applied: 0,
        skipped: 0,
        failed: 1,
        errors: ['Disk full'],
        warnings: [],
      });

      render(
        <ModStudioModal
          open
          gameId="gi-1"
          folderPath="C:/mods/Amber"
          folderName="Amber"
          onClose={onClose}
          onMutated={onMutated}
        />,
      );

      await waitFor(() => {
        expect(screen.getByRole('button', { name: /Beach Hourglass/ })).toBeTruthy();
      });

      // Beach Hourglass sets both material + body shape
      fireEvent.click(screen.getByRole('button', { name: /Beach Hourglass/ }));
      fireEvent.click(screen.getByRole('button', { name: /glossy_skin\.apply/ }));

      await waitFor(() => {
        expect(commands.glossySkinApply).toHaveBeenCalledTimes(1);
      });
      // Because material apply failed, bodyShapeApply MUST NOT run
      expect(commands.bodyShapeApply).not.toHaveBeenCalled();

      // And variantDirty MUST still be true (Back button prompts unsaved discard instead of closing!)
      fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.back_btn' }));
      expect(onClose).not.toHaveBeenCalled();
      expect(screen.getByText('glossy_skin.unsaved_changes_hint:{"count":1}')).toBeTruthy();
      fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.keep_editing' }));

      // Now both material + body succeed -> onMutated fires ONCE and no duplicate window event from hooks!
      vi.mocked(commands.glossySkinApply).mockResolvedValueOnce({
        applied: 1,
        skipped: 0,
        failed: 0,
        errors: [],
        warnings: [],
      });
      vi.mocked(commands.bodyShapeApply).mockResolvedValueOnce({
        applied: 1,
        skipped: 0,
        failed: 0,
        errors: [],
        warnings: [],
      });

      fireEvent.click(screen.getByRole('button', { name: /glossy_skin\.apply/ }));
      await waitFor(() => {
        expect(commands.bodyShapeApply).toHaveBeenCalledTimes(1);
      });
      expect(onMutated).toHaveBeenCalledTimes(1);
      expect(dispatchedEvents).toHaveLength(0);
    } finally {
      window.removeEventListener('emmm:glossy-skin-mutated', listener);
    }
  });

  it('reloads both glossySkinPreview and bodyShapePreview on Mod Doctor Rescan and notifies on AutoVariant save', async () => {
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

    const fixBtn = await screen.findByRole('button', { name: /glossy_skin\.tab_fix_tools/ });
    fireEvent.click(fixBtn);

    await waitFor(() => {
      expect(commands.bodyShapePreview).toHaveBeenCalledTimes(1);
    });

    vi.mocked(commands.glossySkinPreview).mockClear();
    vi.mocked(commands.bodyShapePreview).mockClear();

    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.doctor_rescan' }));

    await waitFor(() => {
      expect(commands.glossySkinPreview).toHaveBeenCalledTimes(1);
      expect(commands.bodyShapePreview).toHaveBeenCalledTimes(1);
    });

    // Expand AutoVariantSection -> verify localized trigger/operator keys & onMutated + getModPreferences reload on save
    vi.mocked(commands.getModPreferences).mockClear();
    fireEvent.click(screen.getByRole('button', { name: /preview:auto_variant\.title/ }));
    expect(
      screen.getByRole('option', { name: 'preview:auto_variant.trigger_region' }),
    ).toBeTruthy();
    expect(screen.getByRole('option', { name: 'preview:auto_variant.op_eq' })).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: /preview:auto_variant\.save_rules/ }));
    await waitFor(() => {
      expect(commands.applyAutoVariant).toHaveBeenCalledTimes(1);
      expect(commands.getModPreferences).toHaveBeenCalledTimes(1);
      expect(onMutated).toHaveBeenCalledTimes(1);
    });
  });

  it('preserves active Hair Ombre when switching non-gradient base presets and uses crisp default mix', async () => {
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
      expect(screen.getByRole('button', { name: 'glossy_skin.tab_recolor' })).toBeTruthy();
    });
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.tab_recolor' }));

    // Enable Hair Recolor
    const hairToggle = screen.getByRole('checkbox', { name: 'glossy_skin.recolor_target_hair' });
    fireEvent.click(hairToggle);

    // Enable Ombre -> should activate strong visible default mix (>= 75%)
    const ombreToggle = screen.getByRole('checkbox', { name: 'glossy_skin.recolor_hair_ombre' });
    fireEvent.click(ombreToggle);
    const tipPicker = screen.getByLabelText('glossy_skin.recolor_hair_tip_color');
    fireEvent.change(tipPicker, { target: { value: '#00ffaa' } });

    // Switch base preset to non-gradient Ocean -> Ombre MUST stay active with user's #00ffaa tip!
    const oceanBtn = screen.getByRole('button', { name: 'glossy_skin.recolor_color_ocean' });
    fireEvent.click(oceanBtn);

    // Adjust per-lock Strand Depth slider
    const strandDepthSlider = screen.getByLabelText('glossy_skin.recolor_hair_strand_depth');
    fireEvent.change(strandDepthSlider, { target: { value: '55' } });

    expect(
      (screen.getByRole('checkbox', { name: 'glossy_skin.recolor_hair_ombre' }) as HTMLInputElement)
        .checked,
    ).toBe(true);

    // Apply and assert submitted payload preserves custom ombre tip_hex + strong gradient_mix + strand_depth
    fireEvent.click(screen.getByRole('button', { name: /glossy_skin\.apply/ }));
    await waitFor(() => {
      expect(commands.glossySkinApply).toHaveBeenCalledTimes(1);
    });
    const sentParams = vi.mocked(commands.glossySkinApply).mock.calls[0]?.[3];
    const hairLayer = sentParams?.recolor_layers?.find((l) => l.target === 'hair');
    expect(hairLayer?.preset).toBe('ocean');
    expect(hairLayer?.tip_hex).toBe('#00ffaa');
    expect(hairLayer?.gradient_mix ?? 0).toBeGreaterThanOrEqual(75);
    expect(hairLayer?.strand_depth).toBe(55);
  });
});
