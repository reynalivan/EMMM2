import { useEffect, useState } from 'react';

let cachedProbe: boolean | null = null;

function hasWebGl2Fallback(): boolean {
  try {
    const canvas = document.createElement('canvas');
    return Boolean(canvas.getContext('webgl2'));
  } catch {
    return false;
  }
}

/**
 * Probes WebGPU adapter availability (or Three.js WebGPURenderer WebGL2 backend fallback)
 * once per session without throwing or creating a persistent heavyweight rendering context.
 */
export function useWebGpuAvailability(): boolean {
  const [available, setAvailable] = useState<boolean>(cachedProbe ?? false);

  useEffect(() => {
    if (cachedProbe !== null) {
      setAvailable(cachedProbe);
      return;
    }
    let cancelled = false;
    const probe = async () => {
      try {
        const nav = navigator as Navigator & {
          gpu?: { requestAdapter?: () => Promise<unknown | null> };
        };
        if (nav.gpu && typeof nav.gpu.requestAdapter === 'function') {
          const adapter = await nav.gpu.requestAdapter();
          if (adapter) {
            cachedProbe = true;
            if (!cancelled) setAvailable(true);
            return;
          }
        }
        const webgl2Available = hasWebGl2Fallback();
        cachedProbe = webgl2Available;
        if (!cancelled) setAvailable(webgl2Available);
      } catch (error) {
        console.warn('WebGPU/WebGL2 probe failed:', error);
        const webgl2Available = hasWebGl2Fallback();
        cachedProbe = webgl2Available;
        if (!cancelled) setAvailable(webgl2Available);
      }
    };
    void probe();
    return () => {
      cancelled = true;
    };
  }, []);

  return available;
}
