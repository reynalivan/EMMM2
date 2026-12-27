import { useEffect, useRef } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@/tests/testing/test-utils';
import { useTaskCenterStore } from '@/shared/model/taskCenterStore';
import { DEFAULT_LIGHTING_CONFIG, type Mod3dLightingConfig } from '../model/lightingConfig';
import type { Mod3dScenePayload, WebGpuViewportHandle } from '../engine/webGpuEngineTypes';
import { BatchCoverGeneratorModal } from './BatchCoverGeneratorModal';

const {
  mockGetModThumbnails,
  mockPasteThumbnail,
  mockLoadMod3dScene,
  mockLoadPersistedLightingConfig,
  viewportTracker,
} = vi.hoisted(() => ({
  mockGetModThumbnails: vi.fn(),
  mockPasteThumbnail: vi.fn(),
  mockLoadMod3dScene: vi.fn(),
  mockLoadPersistedLightingConfig: vi.fn(),
  viewportTracker: {
    mountCount: 0,
    unmountCount: 0,
    appliedPayloads: [] as string[],
    captureImpl: async (_title: string): Promise<string | null> => btoa('webp-bytes'),
    setCameraPresetSpy: vi.fn(),
  },
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    getModThumbnails: mockGetModThumbnails,
    pasteThumbnail: mockPasteThumbnail,
  },
}));

vi.mock('../engine/loadMod3dScene', () => ({
  loadMod3dScene: mockLoadMod3dScene,
}));

vi.mock('../model/lightingConfig', async () => {
  const actual =
    await vi.importActual<typeof import('../model/lightingConfig')>('../model/lightingConfig');
  return {
    ...actual,
    loadPersistedLightingConfig: mockLoadPersistedLightingConfig,
  };
});

vi.mock('./LiveMod3dViewport', () => ({
  LiveMod3dViewport: ({
    payloadOverride,
    onViewportHandle,
  }: {
    payloadOverride?: Mod3dScenePayload;
    onViewportHandle?: (handle: WebGpuViewportHandle | null) => void;
  }) => {
    const titleRef = useRef(payloadOverride?.title ?? '');
    const handleRef = useRef<WebGpuViewportHandle | null>(null);

    useEffect(() => {
      viewportTracker.mountCount += 1;
      const handle: WebGpuViewportHandle = {
        updateLighting: vi.fn(),
        setPayload: vi.fn((p) => {
          titleRef.current = p.title;
        }),
        setHiddenDrawIds: vi.fn(),
        setCameraPreset: viewportTracker.setCameraPresetSpy,
        setAutoRotate: vi.fn(),
        fitToVisible: vi.fn(),
        resetView: vi.fn(),
        attachToContainer: vi.fn(),
        detachFromContainer: vi.fn(),
        waitUntilReady: vi.fn().mockResolvedValue(undefined),
        captureSnapshotBase64: vi.fn(() => viewportTracker.captureImpl(titleRef.current)),
        dispose: vi.fn(),
      };
      handleRef.current = handle;
      onViewportHandle?.(handle);
      return () => {
        viewportTracker.unmountCount += 1;
        onViewportHandle?.(null);
      };
    }, [onViewportHandle]);

    useEffect(() => {
      if (payloadOverride) {
        titleRef.current = payloadOverride.title;
        viewportTracker.appliedPayloads.push(payloadOverride.title);
        handleRef.current?.setPayload(payloadOverride);
      }
    }, [payloadOverride]);

    return <div data-testid="mock-batch-viewport">{payloadOverride?.title}</div>;
  },
}));

function makeLoadedScene(title: string) {
  const payload: Mod3dScenePayload = {
    title,
    profileId: 'gimi_toon',
    previewTextureUrl: null,
    hasEmissionMap: false,
    meshes: [
      {
        id: `${title}-mesh`,
        positions: new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0]),
        normals: null,
        uvs: null,
        indices: new Uint16Array([0, 1, 2]),
      },
    ],
  };
  return { payload, warnings: [], fingerprint: `fp-${title}` };
}

describe('BatchCoverGeneratorModal', () => {
  beforeEach(() => {
    mockGetModThumbnails.mockReset();
    mockPasteThumbnail.mockReset().mockResolvedValue(undefined);
    mockLoadMod3dScene.mockReset();
    mockLoadPersistedLightingConfig.mockReset().mockReturnValue(DEFAULT_LIGHTING_CONFIG);
    viewportTracker.mountCount = 0;
    viewportTracker.unmountCount = 0;
    viewportTracker.appliedPayloads = [];
    viewportTracker.captureImpl = async () => btoa('webp-bytes');
    useTaskCenterStore.setState({ tasks: [] });
  });

  it('reuses a single studio viewport across 2+ mods and passes gameId to loadPersistedLightingConfig', async () => {
    const targets = [
      { folderPath: 'Amber/Mod1', name: 'Mod1' },
      { folderPath: 'Amber/Mod2', name: 'Mod2' },
    ];
    mockGetModThumbnails.mockResolvedValueOnce([null, null]);
    mockLoadMod3dScene
      .mockResolvedValueOnce(makeLoadedScene('Mod1'))
      .mockResolvedValueOnce(makeLoadedScene('Mod2'));
    const onCompleted = vi.fn();

    render(
      <BatchCoverGeneratorModal
        open
        gameId="gimi-game-1"
        gameType={0}
        targets={targets}
        onClose={vi.fn()}
        onCompleted={onCompleted}
      />,
    );

    const generateBtn = await screen.findByRole('button', { name: /Generate/i });
    await waitFor(() => expect(generateBtn).not.toBeDisabled());
    expect(mockLoadPersistedLightingConfig).toHaveBeenCalledWith('gimi-game-1');

    fireEvent.click(generateBtn);

    await waitFor(() => expect(onCompleted).toHaveBeenCalledWith(2));
    expect(viewportTracker.mountCount).toBe(1);
    expect(viewportTracker.appliedPayloads).toEqual(['Mod1', 'Mod2']);
    expect(mockPasteThumbnail).toHaveBeenCalledTimes(2);
    expect(mockPasteThumbnail).toHaveBeenNthCalledWith(
      1,
      'gimi-game-1',
      'Amber/Mod1',
      Array.from(new TextEncoder().encode('webp-bytes')),
    );
    expect(mockPasteThumbnail).toHaveBeenNthCalledWith(
      2,
      'gimi-game-1',
      'Amber/Mod2',
      Array.from(new TextEncoder().encode('webp-bytes')),
    );
  });

  it('does not count cancellation as a failure when stopped mid-batch', async () => {
    const targets = [
      { folderPath: 'Amber/Mod1', name: 'Mod1' },
      { folderPath: 'Amber/Mod2', name: 'Mod2' },
    ];
    mockGetModThumbnails.mockResolvedValueOnce([null, null]);
    mockLoadMod3dScene.mockResolvedValueOnce(makeLoadedScene('Mod1'));

    let rejectCapture!: (err: Error) => void;
    viewportTracker.captureImpl = () =>
      new Promise<string | null>((_resolve, reject) => {
        rejectCapture = reject;
      });
    const onCompleted = vi.fn();

    render(
      <BatchCoverGeneratorModal
        open
        gameId="gimi-game-1"
        gameType={0}
        targets={targets}
        onClose={vi.fn()}
        onCompleted={onCompleted}
      />,
    );

    const generateBtn = await screen.findByRole('button', { name: /Generate/i });
    await waitFor(() => expect(generateBtn).not.toBeDisabled());
    fireEvent.click(generateBtn);

    const stopBtn = await screen.findByRole('button', { name: /Stop/i });
    await waitFor(() => expect(viewportTracker.mountCount).toBe(1));

    // User clicks Stop while capture is in flight, then the in-flight operation rejects.
    fireEvent.click(stopBtn);
    rejectCapture(new Error('Batch cover generation cancelled'));

    await waitFor(() => expect(onCompleted).toHaveBeenCalledWith(0));
    const task = useTaskCenterStore
      .getState()
      .tasks.find((item) => item.id === 'batch-3d-cover-generator');
    expect(task?.status).toBe('cancelled');
    expect(task?.detail).toContain('0 skipped');
  });

  it('surfaces formatted error details in lastLog when capture fails unexpectedly', async () => {
    const targets = [{ folderPath: 'Amber/BrokenMod', name: 'BrokenMod' }];
    mockGetModThumbnails.mockResolvedValueOnce([null]);
    mockLoadMod3dScene.mockResolvedValueOnce(makeLoadedScene('BrokenMod'));
    viewportTracker.captureImpl = async () => null;
    const warnSpy = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const onCompleted = vi.fn();

    render(
      <BatchCoverGeneratorModal
        open
        gameId="gimi-game-1"
        gameType={0}
        targets={targets}
        onClose={vi.fn()}
        onCompleted={onCompleted}
      />,
    );

    const generateBtn = await screen.findByRole('button', { name: /Generate/i });
    await waitFor(() => expect(generateBtn).not.toBeDisabled());
    fireEvent.click(generateBtn);

    await waitFor(() => expect(onCompleted).toHaveBeenCalledWith(0));
    expect(screen.getByText(/Snapshot capture returned empty output/i)).toBeInTheDocument();
    expect(warnSpy).toHaveBeenCalled();
    warnSpy.mockRestore();
  });

  it('memoizes loadPersistedLightingConfig across progress re-renders while open', async () => {
    const customConfig: Mod3dLightingConfig = { ...DEFAULT_LIGHTING_CONFIG, preset: 'sunset' };
    mockLoadPersistedLightingConfig.mockReturnValue(customConfig);
    mockGetModThumbnails.mockResolvedValueOnce([null]);
    mockLoadMod3dScene.mockResolvedValueOnce(makeLoadedScene('Mod1'));
    const onCompleted = vi.fn();

    render(
      <BatchCoverGeneratorModal
        open
        gameId="gimi-memo"
        gameType={0}
        targets={[{ folderPath: 'Amber/Mod1', name: 'Mod1' }]}
        onClose={vi.fn()}
        onCompleted={onCompleted}
      />,
    );

    const generateBtn = await screen.findByRole('button', { name: /Generate/i });
    await waitFor(() => expect(generateBtn).not.toBeDisabled());
    fireEvent.click(generateBtn);
    await waitFor(() => expect(onCompleted).toHaveBeenCalledWith(1));

    // Only called once when opened for `gimi-memo`, NOT re-read on every state tick.
    expect(mockLoadPersistedLightingConfig).toHaveBeenCalledTimes(1);
  });

  it('switches to portrait camera preset when Portrait framing is selected', async () => {
    viewportTracker.setCameraPresetSpy.mockClear();
    mockGetModThumbnails.mockResolvedValueOnce([null]);
    mockLoadMod3dScene.mockResolvedValueOnce(makeLoadedScene('AmberPortrait'));
    const onCompleted = vi.fn();

    render(
      <BatchCoverGeneratorModal
        open
        gameId="gimi-portrait"
        gameType={0}
        targets={[{ folderPath: 'Amber/Portrait', name: 'AmberPortrait' }]}
        onClose={vi.fn()}
        onCompleted={onCompleted}
      />,
    );

    const portraitBtn = await screen.findByRole('button', { name: /Portrait/i });
    fireEvent.click(portraitBtn);
    const generateBtn = await screen.findByRole('button', { name: /Generate/i });
    await waitFor(() => expect(generateBtn).not.toBeDisabled());
    fireEvent.click(generateBtn);
    await waitFor(() => expect(onCompleted).toHaveBeenCalledWith(1));

    expect(viewportTracker.setCameraPresetSpy).toHaveBeenCalledWith('portrait');
  });
});
