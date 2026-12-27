import type { Mod3dScenePayload, Mod3dTextureSetUrls, ParsedMeshInput } from './webGpuEngineTypes';

export const DEFAULT_YAW = 0.25;
export const DEFAULT_PITCH = 0.12;
export const DEFAULT_DISTANCE = 3.2;
export const DEFAULT_TARGET_Y = 0.85;

export async function runWithConcurrency<T>(
  items: readonly T[],
  limit: number,
  worker: (item: T) => Promise<void>,
): Promise<void> {
  if (items.length === 0) return;
  let nextIndex = 0;
  const runners = Array.from({ length: Math.min(limit, items.length) }, async () => {
    while (nextIndex < items.length) {
      const idx = nextIndex;
      nextIndex += 1;
      await worker(items[idx]);
    }
  });
  await Promise.all(runners);
}

export function isExternalAssetRef(relPath: string | null | undefined): boolean {
  if (!relPath) return false;
  const lower = relPath.toLowerCase();
  return (
    lower.startsWith('baseasset::') ||
    lower.startsWith('cachedbaseasset::') ||
    lower.startsWith('crossmod::')
  );
}

export function resolveMeshTexSet(
  payload: Mod3dScenePayload,
  mesh?: ParsedMeshInput,
): Mod3dTextureSetUrls {
  return {
    diffuseUrl: mesh?.textures?.diffuseUrl ?? payload.previewTextureUrl ?? null,
    lightMapUrl: mesh?.textures?.lightMapUrl ?? payload.lightMapUrl ?? null,
    normalMapUrl: mesh?.textures?.normalMapUrl ?? payload.normalMapUrl ?? null,
    emissionMapUrl: mesh?.textures?.emissionMapUrl ?? payload.emissionMapUrl ?? null,
  };
}

export function texSetKey(set: Mod3dTextureSetUrls): string {
  return `${set.diffuseUrl ?? ''}|${set.lightMapUrl ?? ''}|${set.normalMapUrl ?? ''}|${set.emissionMapUrl ?? ''}`;
}

export function encodeCanvasWebpBase64(canvas: HTMLCanvasElement): Promise<string | null> {
  return new Promise<string | null>((resolve) => {
    canvas.toBlob(
      (blob) => {
        if (!blob || blob.size === 0) {
          resolve(null);
          return;
        }
        const reader = new FileReader();
        reader.onloadend = () => {
          const result = typeof reader.result === 'string' ? reader.result : '';
          const comma = result.indexOf(',');
          resolve(comma >= 0 ? result.slice(comma + 1) : null);
        };
        reader.onerror = () => resolve(null);
        reader.readAsDataURL(blob);
      },
      'image/webp',
      0.85,
    );
  });
}

export function bindOrbitPointerControls(params: {
  domElement: HTMLCanvasElement;
  onOrbit: (dx: number, dy: number) => void;
  onPan: (dx: number, dy: number) => void;
  onZoom: (deltaY: number) => void;
  onReset: () => void;
  onDragModeChange: (mode: 'none' | 'orbit' | 'pan') => void;
}): () => void {
  const { domElement, onOrbit, onPan, onZoom, onReset, onDragModeChange } = params;
  let dragMode: 'none' | 'orbit' | 'pan' = 'none';
  let lastX = 0;
  let lastY = 0;

  const onContextMenu = (event: MouseEvent) => {
    event.preventDefault();
  };
  const onPointerDown = (event: PointerEvent) => {
    dragMode = event.button === 2 || event.shiftKey ? 'pan' : 'orbit';
    onDragModeChange(dragMode);
    lastX = event.clientX;
    lastY = event.clientY;
    domElement.setPointerCapture?.(event.pointerId);
  };
  const onPointerMove = (event: PointerEvent) => {
    if (dragMode === 'none') return;
    const dx = event.clientX - lastX;
    const dy = event.clientY - lastY;
    lastX = event.clientX;
    lastY = event.clientY;
    if (dragMode === 'orbit') {
      onOrbit(dx, dy);
    } else {
      onPan(dx, dy);
    }
  };
  const onPointerUp = () => {
    dragMode = 'none';
    onDragModeChange('none');
  };
  const onWheel = (event: WheelEvent) => {
    event.preventDefault();
    onZoom(event.deltaY);
  };

  domElement.addEventListener('contextmenu', onContextMenu);
  domElement.addEventListener('pointerdown', onPointerDown);
  domElement.addEventListener('pointermove', onPointerMove);
  domElement.addEventListener('pointerup', onPointerUp);
  domElement.addEventListener('pointercancel', onPointerUp);
  domElement.addEventListener('wheel', onWheel, { passive: false });
  domElement.addEventListener('dblclick', onReset);

  return () => {
    domElement.removeEventListener('contextmenu', onContextMenu);
    domElement.removeEventListener('pointerdown', onPointerDown);
    domElement.removeEventListener('pointermove', onPointerMove);
    domElement.removeEventListener('pointerup', onPointerUp);
    domElement.removeEventListener('pointercancel', onPointerUp);
    domElement.removeEventListener('wheel', onWheel);
    domElement.removeEventListener('dblclick', onReset);
  };
}
