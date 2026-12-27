import { useEffect } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@/tests/testing/test-utils';
import { DEFAULT_LIGHTING_CONFIG } from '../model/lightingConfig';
import type { Mod3dScenePayload } from '../engine/webGpuEngine';
import { LightingStudioModal } from './LightingStudioModal';

const { mockImportFace, mockDownloadFace } = vi.hoisted(() => ({
  mockImportFace: vi.fn(),
  mockDownloadFace: vi.fn(),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    importMod3dFaceFromFrameDumpCmd: mockImportFace,
    downloadMod3dFaceAssetsCmd: mockDownloadFace,
  },
}));

const { mockSetHiddenDrawIds, mockSetCameraPreset, mockSetAutoRotate, mockFitToVisible } =
  vi.hoisted(() => ({
    mockSetHiddenDrawIds: vi.fn(),
    mockSetCameraPreset: vi.fn(),
    mockSetAutoRotate: vi.fn(),
    mockFitToVisible: vi.fn(),
  }));

vi.mock('./SharedWebGpuViewport', () => ({
  SharedWebGpuViewport: ({
    hiddenDrawIds,
    onReadyHandle,
  }: {
    hiddenDrawIds?: ReadonlySet<string>;
    onReadyHandle?: (handle: unknown) => void;
  }) => {
    useEffect(() => {
      onReadyHandle?.({
        updateLighting: vi.fn(),
        setPayload: vi.fn(),
        setHiddenDrawIds: mockSetHiddenDrawIds,
        setCameraPreset: mockSetCameraPreset,
        setAutoRotate: mockSetAutoRotate,
        fitToVisible: mockFitToVisible,
        resetView: vi.fn(),
        waitUntilReady: async () => {},
        captureSnapshotBase64: async () => null,
        dispose: vi.fn(),
      });
    }, [onReadyHandle]);

    useEffect(() => {
      mockSetHiddenDrawIds(hiddenDrawIds ? Array.from(hiddenDrawIds).sort() : []);
    }, [hiddenDrawIds]);

    return <div data-testid="mock-shared-viewport" />;
  },
}));

function buildPayloadWithToggles(): Mod3dScenePayload {
  return {
    title: 'TravelerBoy',
    profileId: 'gimi_toon',
    previewTextureUrl: null,
    hasEmissionMap: false,
    toggles: [
      {
        var_name: '$Hair',
        label: 'Hair',
        key: '9',
        values: [0, 1],
        default_value: 1,
      },
    ],
    meshes: [
      {
        id: 'draw-base',
        label: 'TravelerBoyHead',
        condition: null,
        positions: new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0]),
        normals: null,
        uvs: null,
        indices: new Uint16Array([0, 1, 2]),
      },
      {
        id: 'draw-braid',
        label: 'TravelerBoyHead',
        condition: '$Hair == 0',
        positions: new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0]),
        normals: null,
        uvs: null,
        indices: new Uint16Array([0, 1, 2]),
      },
      {
        id: 'draw-long',
        label: 'TravelerBoyHead',
        condition: '$Hair == 1',
        positions: new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0]),
        normals: null,
        uvs: null,
        indices: new Uint16Array([0, 1, 2]),
      },
    ],
  };
}

describe('LightingStudioModal', () => {
  it('hides inactive toggle variants by default and updates visibility + camera presets interactively', async () => {
    mockSetHiddenDrawIds.mockClear();
    mockSetCameraPreset.mockClear();
    mockSetAutoRotate.mockClear();
    mockFitToVisible.mockClear();
    const onToggleVarsChange = vi.fn();
    const onConfigChange = vi.fn();

    render(
      <LightingStudioModal
        open
        gameId="gimi"
        payload={buildPayloadWithToggles()}
        initialConfig={DEFAULT_LIGHTING_CONFIG}
        onConfigChange={onConfigChange}
        onToggleVarsChange={onToggleVarsChange}
        onClose={vi.fn()}
      />,
    );

    expect(mockSetHiddenDrawIds).toHaveBeenCalledWith(['draw-braid']);

    // Toggles tab opens automatically when the mod exposes toggle variables.
    fireEvent.click(screen.getByRole('button', { name: '0' }));
    expect(mockSetHiddenDrawIds).toHaveBeenLastCalledWith(['draw-long']);
    expect(onToggleVarsChange).toHaveBeenCalledWith({ $Hair: 0 });

    fireEvent.click(screen.getByRole('button', { name: /Back/i }));
    await Promise.resolve();
    expect(mockSetCameraPreset).toHaveBeenCalledWith('back');

    fireEvent.click(screen.getByRole('button', { name: /Spin/i }));
    expect(mockSetAutoRotate).toHaveBeenCalledWith(true);

    fireEvent.click(screen.getByRole('tab', { name: /Look/i }));
    fireEvent.click(screen.getByRole('checkbox', { name: /Show back faces/i }));
    expect(onConfigChange).toHaveBeenCalledWith(expect.objectContaining({ doubleSided: false }));
  });

  it('imports missing face mesh and triggers onFaceImported reload', async () => {
    mockImportFace.mockResolvedValueOnce({
      character_name: 'TravelerBoy',
      imported_files: 3,
      source_dir: 'C:/FrameAnalysis-1',
    });
    const onFaceImported = vi.fn();

    render(
      <LightingStudioModal
        open
        gameId="gimi"
        folderPath="Amber/AmberBunnyGirl"
        payload={buildPayloadWithToggles()}
        initialConfig={DEFAULT_LIGHTING_CONFIG}
        onConfigChange={vi.fn()}
        onFaceImported={onFaceImported}
        onClose={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: /Add Face/i }));
    fireEvent.click(screen.getByRole('button', { name: /Auto-find capture/i }));
    await waitFor(() =>
      expect(mockImportFace).toHaveBeenCalledWith(
        'gimi',
        'TravelerBoyHead',
        null,
        'Amber/AmberBunnyGirl',
      ),
    );
    expect(onFaceImported).toHaveBeenCalledOnce();
  });

  it('preserves toggleVars and hiddenDrawIds when parent reloads payload with cloned toggles array', () => {
    mockSetHiddenDrawIds.mockClear();
    const onToggleVarsChange = vi.fn();
    const firstPayload = buildPayloadWithToggles();

    const { rerender } = render(
      <LightingStudioModal
        open
        gameId="gimi"
        folderPath="Traveler/ModA"
        payload={firstPayload}
        initialConfig={DEFAULT_LIGHTING_CONFIG}
        onConfigChange={vi.fn()}
        onToggleVarsChange={onToggleVarsChange}
        onClose={vi.fn()}
      />,
    );

    // User selects toggle value 0 and manually hides draw-base in Parts tab.
    fireEvent.click(screen.getByRole('button', { name: '0' }));
    expect(mockSetHiddenDrawIds).toHaveBeenLastCalledWith(['draw-long']);

    fireEvent.click(screen.getByRole('tab', { name: /Parts/i }));
    const partButtons = screen.getAllByRole('button', { name: /TravelerBoyHead/i });
    fireEvent.click(partButtons[0]!);
    expect(mockSetHiddenDrawIds).toHaveBeenLastCalledWith(['draw-base', 'draw-long']);

    // Simulate parent reloading payload with freshly cloned toggles array for the same mod.
    const reloadedPayload = buildPayloadWithToggles();
    rerender(
      <LightingStudioModal
        open
        gameId="gimi"
        folderPath="Traveler/ModA"
        payload={reloadedPayload}
        initialConfig={DEFAULT_LIGHTING_CONFIG}
        onConfigChange={vi.fn()}
        onToggleVarsChange={onToggleVarsChange}
        onClose={vi.fn()}
      />,
    );

    // Both toggle selection ($Hair=0 -> draw-long hidden) and manual hidden part (draw-base) persist.
    expect(mockSetHiddenDrawIds).toHaveBeenLastCalledWith(['draw-base', 'draw-long']);

    // Switching to a different mod resets toggleVars and hiddenDrawIds back to defaults.
    rerender(
      <LightingStudioModal
        open
        gameId="gimi"
        folderPath="Traveler/ModB"
        payload={buildPayloadWithToggles()}
        initialConfig={DEFAULT_LIGHTING_CONFIG}
        onConfigChange={vi.fn()}
        onToggleVarsChange={onToggleVarsChange}
        onClose={vi.fn()}
      />,
    );
    expect(mockSetHiddenDrawIds).toHaveBeenLastCalledWith(['draw-braid']);
  });

  it('delegates in-viewport Download Face click to handleDownloadFace and calls onFaceImported', async () => {
    mockDownloadFace.mockReset();
    let resolveDownload!: (value: boolean) => void;
    mockDownloadFace.mockImplementationOnce(
      () =>
        new Promise<boolean>((resolve) => {
          resolveDownload = resolve;
        }),
    );
    const onFaceImported = vi.fn();

    render(
      <LightingStudioModal
        open
        gameId="gimi"
        folderPath="Amber/AmberBunnyGirl"
        payload={buildPayloadWithToggles()}
        initialConfig={DEFAULT_LIGHTING_CONFIG}
        onConfigChange={vi.fn()}
        onFaceImported={onFaceImported}
        onClose={vi.fn()}
      />,
    );

    // Both viewport overlay and sidebar render Get Face buttons; first is inside LiveMod3dViewport.
    const downloadButtons = screen.getAllByRole('button', { name: /Get Face/i });
    expect(downloadButtons.length).toBeGreaterThanOrEqual(2);

    fireEvent.click(downloadButtons[0]!);
    expect(mockDownloadFace).toHaveBeenCalledWith('gimi', 'Amber/AmberBunnyGirl');

    // Busy state reflects in-flight download on viewport button too.
    await waitFor(() => {
      const busyButtons = screen.getAllByRole('button', { name: /Downloading/i });
      expect(busyButtons.length).toBeGreaterThanOrEqual(2);
      expect(busyButtons[0]).toBeDisabled();
    });

    resolveDownload(true);
    await waitFor(() => expect(onFaceImported).toHaveBeenCalledOnce());
  });
});
