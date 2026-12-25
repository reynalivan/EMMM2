import { useEffect, useRef, useState } from 'react';
import { Loader2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { Mod3dLightingConfig } from '../model/lightingConfig';
import type {
  Mod3dQualityTier,
  Mod3dScenePayload,
  WebGpuViewportHandle,
} from '../engine/webGpuEngine';

interface SharedWebGpuViewportProps {
  payload: Mod3dScenePayload;
  config: Mod3dLightingConfig;
  hiddenDrawIds?: ReadonlySet<string>;
  qualityTier?: Mod3dQualityTier;
  isLoading?: boolean;
  fallbackImageUrl?: string | null;
  className?: string;
  onUnavailable?: () => void;
  onReadyHandle?: (handle: WebGpuViewportHandle | null) => void;
}

// Single reusable WebGPU renderer for 3D hover cards to avoid adapter init/shader compile per hover.
let pooledCardViewport: WebGpuViewportHandle | null = null;
let pooledCardOwnerToken: symbol | null = null;

export function SharedWebGpuViewport({
  payload,
  config,
  hiddenDrawIds,
  qualityTier = 'studio',
  isLoading = false,
  fallbackImageUrl = null,
  className = 'h-full w-full',
  onUnavailable,
  onReadyHandle,
}: SharedWebGpuViewportProps) {
  const { t } = useTranslation(['preview']);
  const containerRef = useRef<HTMLDivElement | null>(null);
  const handleRef = useRef<WebGpuViewportHandle | null>(null);
  const payloadRef = useRef<Mod3dScenePayload>(payload);
  const configRef = useRef<Mod3dLightingConfig>(config);
  const onUnavailableRef = useRef(onUnavailable);
  const onReadyHandleRef = useRef(onReadyHandle);
  const [status, setStatus] = useState<'loading' | 'ready' | 'error'>('loading');

  useEffect(() => {
    payloadRef.current = payload;
  }, [payload]);

  useEffect(() => {
    configRef.current = config;
  }, [config]);

  useEffect(() => {
    onUnavailableRef.current = onUnavailable;
  }, [onUnavailable]);

  useEffect(() => {
    onReadyHandleRef.current = onReadyHandle;
  }, [onReadyHandle]);

  useEffect(() => {
    const container = containerRef.current;
    if (!container) return;
    let cancelled = false;
    const ownerToken = Symbol('card-viewport-owner');
    const isCard = qualityTier === 'card';

    const init = async () => {
      try {
        if (isCard && pooledCardViewport) {
          pooledCardOwnerToken = ownerToken;
          pooledCardViewport.attachToContainer(container);
          pooledCardViewport.updateLighting(configRef.current);
          pooledCardViewport.setPayload(payloadRef.current);
          handleRef.current = pooledCardViewport;
          onReadyHandleRef.current?.(pooledCardViewport);
          setStatus('ready');
          return;
        }

        const { createWebGpuViewport } = await import('../engine/webGpuEngine');
        if (cancelled) return;
        const handle = await createWebGpuViewport(
          container,
          payloadRef.current,
          configRef.current,
          { qualityTier },
        );
        if (cancelled) {
          handle.dispose();
          return;
        }
        if (isCard) {
          if (pooledCardViewport && pooledCardViewport !== handle) {
            pooledCardViewport.dispose();
          }
          pooledCardViewport = handle;
          pooledCardOwnerToken = ownerToken;
        }
        handleRef.current = handle;
        onReadyHandleRef.current?.(handle);
        setStatus('ready');
      } catch (error) {
        console.warn('WebGPU viewport initialization failed:', error);
        if (!cancelled) {
          setStatus('error');
          onUnavailableRef.current?.();
        }
      }
    };

    void init();
    return () => {
      cancelled = true;
      onReadyHandleRef.current?.(null);
      const current = handleRef.current;
      handleRef.current = null;
      if (!current) return;
      if (isCard && current === pooledCardViewport) {
        if (pooledCardOwnerToken === ownerToken) {
          pooledCardOwnerToken = null;
          current.detachFromContainer();
        }
        return;
      }
      current.dispose();
    };
  }, [qualityTier]);

  useEffect(() => {
    if (status === 'ready') {
      handleRef.current?.updateLighting(config);
    }
  }, [config, status]);

  useEffect(() => {
    if (status === 'ready') {
      handleRef.current?.setPayload(payload);
    }
  }, [payload, status]);

  useEffect(() => {
    if (status === 'ready' && hiddenDrawIds) {
      handleRef.current?.setHiddenDrawIds(hiddenDrawIds);
    }
  }, [hiddenDrawIds, status]);

  const hasMeshes = payload.meshes.length > 0;
  const showFallbackBackdrop =
    isLoading || status === 'loading' || (status === 'ready' && !hasMeshes);
  const backdropUrl = fallbackImageUrl ?? payload.previewTextureUrl;

  if (status === 'error') {
    return (
      <div className="flex h-full w-full items-center justify-center bg-base-300/80 p-4 text-center text-xs text-base-content/70">
        {t('preview:studio3d.webgpu_unavailable')}
      </div>
    );
  }

  return (
    <div className={`relative overflow-hidden bg-base-300 ${className}`}>
      <div
        ref={containerRef}
        className={`h-full w-full cursor-grab transition-opacity duration-200 active:cursor-grabbing ${
          hasMeshes && !isLoading && status === 'ready' ? 'opacity-100' : 'opacity-0'
        }`}
      />
      {showFallbackBackdrop && (
        <div className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center overflow-hidden bg-base-300">
          {backdropUrl && (
            <img
              src={backdropUrl}
              alt=""
              aria-hidden="true"
              className={`h-full w-full object-cover object-top transition-all duration-200 ${
                isLoading || status === 'loading' ? 'scale-105 opacity-35 blur-md' : 'opacity-90'
              }`}
            />
          )}
          {(isLoading || status === 'loading') && (
            <div className="absolute inset-0 flex flex-col items-center justify-center gap-2 text-xs text-base-content/80">
              <Loader2 size={20} className="animate-spin text-primary" aria-hidden="true" />
              <span>{t('preview:studio3d.loading')}</span>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
