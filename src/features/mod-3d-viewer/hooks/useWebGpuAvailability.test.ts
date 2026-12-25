import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderHook, waitFor } from '@/tests/testing/test-utils';

describe('useWebGpuAvailability', () => {
  beforeEach(() => {
    vi.resetModules();
    vi.restoreAllMocks();
  });

  it('returns true when WebGPU adapter is unavailable but WebGL2 context is supported', async () => {
    Object.defineProperty(navigator, 'gpu', {
      value: undefined,
      configurable: true,
    });
    const origCreate = document.createElement.bind(document);
    vi.spyOn(document, 'createElement').mockImplementation((tagName: string) => {
      if (tagName === 'canvas') {
        return {
          getContext: (id: string) => (id === 'webgl2' ? {} : null),
        } as unknown as HTMLCanvasElement;
      }
      return origCreate(tagName);
    });

    const { useWebGpuAvailability } = await import('./useWebGpuAvailability');
    const { result } = renderHook(() => useWebGpuAvailability());
    await waitFor(() => expect(result.current).toBe(true));
  });

  it('returns false when neither WebGPU nor WebGL2 is available', async () => {
    Object.defineProperty(navigator, 'gpu', {
      value: undefined,
      configurable: true,
    });
    const origCreate = document.createElement.bind(document);
    vi.spyOn(document, 'createElement').mockImplementation((tagName: string) => {
      if (tagName === 'canvas') {
        return { getContext: () => null } as unknown as HTMLCanvasElement;
      }
      return origCreate(tagName);
    });

    const { useWebGpuAvailability } = await import('./useWebGpuAvailability');
    const { result } = renderHook(() => useWebGpuAvailability());
    await waitFor(() => expect(result.current).toBe(false));
  });
});
