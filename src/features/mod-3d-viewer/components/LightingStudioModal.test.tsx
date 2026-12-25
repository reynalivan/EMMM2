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
});
