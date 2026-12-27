import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { render, waitFor } from '@/tests/testing/test-utils';
import { DEFAULT_LIGHTING_CONFIG, type Mod3dLightingConfig } from '../model/lightingConfig';
import type { Mod3dScenePayload, WebGpuViewportHandle } from '../engine/webGpuEngineTypes';
import { SharedWebGpuViewport, disposePooledCardViewport } from './SharedWebGpuViewport';

const { mockCreateWebGpuViewport } = vi.hoisted(() => ({
  mockCreateWebGpuViewport: vi.fn(),
}));

vi.mock('../engine/webGpuEngine', () => ({
  createWebGpuViewport: mockCreateWebGpuViewport,
}));

function makeMockHandle(): WebGpuViewportHandle {
  return {
    updateLighting: vi.fn(),
    setPayload: vi.fn(),
    setHiddenDrawIds: vi.fn(),
    setCameraPreset: vi.fn(),
    setAutoRotate: vi.fn(),
    fitToVisible: vi.fn(),
    resetView: vi.fn(),
    attachToContainer: vi.fn(),
    detachFromContainer: vi.fn(),
    waitUntilReady: vi.fn().mockResolvedValue(undefined),
    captureSnapshotBase64: vi.fn().mockResolvedValue(null),
    dispose: vi.fn(),
  };
}

function makePayload(title: string): Mod3dScenePayload {
  return {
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
}

describe('SharedWebGpuViewport card-pool lifecycle', () => {
  beforeEach(() => {
    mockCreateWebGpuViewport.mockReset();
    disposePooledCardViewport();
  });

  afterEach(() => {
    disposePooledCardViewport();
  });

  it('guards pooled card viewport updates by owner token so overlapping cards do not clobber each other', async () => {
    const pooledHandle = makeMockHandle();
    mockCreateWebGpuViewport.mockResolvedValueOnce(pooledHandle);

    const payloadA = makePayload('CardA');
    const payloadB = makePayload('CardB');

    const cardA = render(
      <SharedWebGpuViewport
        payload={payloadA}
        config={DEFAULT_LIGHTING_CONFIG}
        qualityTier="card"
      />,
    );

    await waitFor(() => expect(mockCreateWebGpuViewport).toHaveBeenCalledTimes(1));

    // Mount Card B while Card A is still mounted — Card B takes ownership of the pooled viewport.
    const cardB = render(
      <SharedWebGpuViewport
        payload={payloadB}
        config={DEFAULT_LIGHTING_CONFIG}
        qualityTier="card"
      />,
    );

    await waitFor(() => expect(pooledHandle.attachToContainer).toHaveBeenCalledTimes(1));
    expect(mockCreateWebGpuViewport).toHaveBeenCalledTimes(1);

    (pooledHandle.updateLighting as ReturnType<typeof vi.fn>).mockClear();
    (pooledHandle.setPayload as ReturnType<typeof vi.fn>).mockClear();
    (pooledHandle.setHiddenDrawIds as ReturnType<typeof vi.fn>).mockClear();
    (pooledHandle.detachFromContainer as ReturnType<typeof vi.fn>).mockClear();

    // Updating Card A (which no longer owns the pooled viewport) must NOT mutate Card B's viewport.
    const nextConfig: Mod3dLightingConfig = { ...DEFAULT_LIGHTING_CONFIG, keyLightIntensity: 0.4 };
    cardA.rerender(
      <SharedWebGpuViewport
        payload={makePayload('CardA-updated')}
        config={nextConfig}
        hiddenDrawIds={new Set(['draw-1'])}
        qualityTier="card"
      />,
    );

    expect(pooledHandle.updateLighting).not.toHaveBeenCalled();
    expect(pooledHandle.setPayload).not.toHaveBeenCalled();
    expect(pooledHandle.setHiddenDrawIds).not.toHaveBeenCalled();

    // Unmounting Card A must NOT detach Card B's active pooled viewport.
    cardA.unmount();
    expect(pooledHandle.detachFromContainer).not.toHaveBeenCalled();

    // Updating Card B (the active owner) DOES apply cleanly.
    const payloadB2 = makePayload('CardB-updated');
    cardB.rerender(
      <SharedWebGpuViewport
        payload={payloadB2}
        config={nextConfig}
        hiddenDrawIds={new Set(['draw-2'])}
        qualityTier="card"
      />,
    );
    expect(pooledHandle.updateLighting).toHaveBeenCalledWith(nextConfig);
    expect(pooledHandle.setPayload).toHaveBeenCalledWith(payloadB2);
    expect(pooledHandle.setHiddenDrawIds).toHaveBeenCalledWith(new Set(['draw-2']));

    cardB.unmount();
    expect(pooledHandle.detachFromContainer).toHaveBeenCalledTimes(1);
  });

  it('skips redundant post-init updateLighting and setPayload calls when props did not change during init', async () => {
    const studioHandle = makeMockHandle();
    mockCreateWebGpuViewport.mockResolvedValueOnce(studioHandle);

    const payload1 = makePayload('Studio1');
    const onReady = vi.fn();

    const { rerender, unmount } = render(
      <SharedWebGpuViewport
        payload={payload1}
        config={DEFAULT_LIGHTING_CONFIG}
        qualityTier="studio"
        onReadyHandle={onReady}
      />,
    );

    await waitFor(() => expect(onReady).toHaveBeenCalledWith(studioHandle));

    // Initial props were already supplied to createWebGpuViewport — no redundant duplicate calls.
    expect(studioHandle.updateLighting).not.toHaveBeenCalled();
    expect(studioHandle.setPayload).not.toHaveBeenCalled();

    // Subsequent prop changes DO invoke updateLighting and setPayload once.
    const payload2 = makePayload('Studio2');
    const config2: Mod3dLightingConfig = { ...DEFAULT_LIGHTING_CONFIG, doubleSided: false };
    rerender(
      <SharedWebGpuViewport
        payload={payload2}
        config={config2}
        qualityTier="studio"
        onReadyHandle={onReady}
      />,
    );
    expect(studioHandle.updateLighting).toHaveBeenCalledTimes(1);
    expect(studioHandle.updateLighting).toHaveBeenCalledWith(config2);
    expect(studioHandle.setPayload).toHaveBeenCalledTimes(1);
    expect(studioHandle.setPayload).toHaveBeenCalledWith(payload2);

    unmount();
    expect(studioHandle.dispose).toHaveBeenCalledTimes(1);
  });

  it('disposes the pooled card viewport when disposePooledCardViewport is called', async () => {
    const firstHandle = makeMockHandle();
    const secondHandle = makeMockHandle();
    mockCreateWebGpuViewport.mockResolvedValueOnce(firstHandle).mockResolvedValueOnce(secondHandle);

    const first = render(
      <SharedWebGpuViewport
        payload={makePayload('First')}
        config={DEFAULT_LIGHTING_CONFIG}
        qualityTier="card"
      />,
    );
    await waitFor(() => expect(mockCreateWebGpuViewport).toHaveBeenCalledTimes(1));
    first.unmount();
    expect(firstHandle.dispose).not.toHaveBeenCalled();

    disposePooledCardViewport();
    expect(firstHandle.dispose).toHaveBeenCalledTimes(1);

    // Next card mount creates a fresh viewport cleanly.
    const second = render(
      <SharedWebGpuViewport
        payload={makePayload('Second')}
        config={DEFAULT_LIGHTING_CONFIG}
        qualityTier="card"
      />,
    );
    await waitFor(() => expect(mockCreateWebGpuViewport).toHaveBeenCalledTimes(2));
    second.unmount();
  });
});
