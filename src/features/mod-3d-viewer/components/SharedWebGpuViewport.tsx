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
let pooledCardInitPromise: Promise<WebGpuViewportHandle> | null = null;
let pooledCardOwnerToken: symbol | null = null;

// eslint-disable-next-line react-refresh/only-export-components
export function disposePooledCardViewport(): void {
  const current = pooledCardViewport;
  pooledCardViewport = null;
  pooledCardInitPromise = null;
  pooledCardOwnerToken = null;
  current?.dispose();
}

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
  const ownerTokenRef = useRef<symbol | null>(null);
  const payloadRef = useRef<Mod3dScenePayload>(payload);
  const configRef = useRef<Mod3dLightingConfig>(config);
  const lastAppliedPayloadRef = useRef<Mod3dScenePayload | null>(null);
  const lastAppliedConfigRef = useRef<Mod3dLightingConfig | null>(null);
  const onUnavailableRef = useRef(onUnavailable);
  const onReadyHandleRef = useRef(onReadyHandle);
  const [status, setStatus] = useState<'loading' | 'ready' | 'error'>('loading');
  const isCard = qualityTier === 'card';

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
    ownerTokenRef.current = ownerToken;

    const init = async () => {
      try {
        if (isCard && pooledCardViewport) {
          pooledCardOwnerToken = ownerToken;
          const nextConfig = configRef.current;
          const nextPayload = payloadRef.current;
          pooledCardViewport.attachToContainer(container);
          pooledCardViewport.updateLighting(nextConfig);
          pooledCardViewport.setPayload(nextPayload);
          lastAppliedConfigRef.current = nextConfig;
          lastAppliedPayloadRef.current = nextPayload;
          handleRef.current = pooledCardViewport;
          onReadyHandleRef.current?.(pooledCardViewport);
          setStatus('ready');
          return;
        }

        const { createWebGpuViewport } = await import('../engine/webGpuEngine');
        if (cancelled) return;
        const initConfig = configRef.current;
        const initPayload = payloadRef.current;
        let handle: WebGpuViewportHandle;
        if (isCard) {
          const isCreator = !pooledCardInitPromise;
          if (!pooledCardInitPromise) {
            pooledCardInitPromise = createWebGpuViewport(container, initPayload, initConfig, {
              qualityTier,
            })
              .then((created) => {
                pooledCardViewport = created;
                return created;
              })
              .finally(() => {
                pooledCardInitPromise = null;
              });
          }
          handle = await pooledCardInitPromise;
          if (cancelled) return;
          pooledCardOwnerToken = ownerToken;
          if (!isCreator) {
            handle.attachToContainer(container);
            handle.updateLighting(configRef.current);
            handle.setPayload(payloadRef.current);
          }
        } else {
          handle = await createWebGpuViewport(container, initPayload, initConfig, {
            qualityTier,
          });
          if (cancelled) {
            handle.dispose();
            return;
          }
        }
        lastAppliedConfigRef.current = initConfig;
        lastAppliedPayloadRef.current = initPayload;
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
      lastAppliedConfigRef.current = null;
      lastAppliedPayloadRef.current = null;
      if (ownerTokenRef.current === ownerToken) {
        ownerTokenRef.current = null;
      }
      if (!current) return;
      if (isCard) {
        if (current === pooledCardViewport && pooledCardOwnerToken === ownerToken) {
          pooledCardOwnerToken = null;
          current.detachFromContainer();
        }
        return;
      }
      current.dispose();
    };
  }, [isCard, qualityTier]);

  useEffect(() => {
    if (status !== 'ready') return;
    if (isCard && pooledCardOwnerToken !== ownerTokenRef.current) return;
    if (lastAppliedConfigRef.current === config) return;
    lastAppliedConfigRef.current = config;
    handleRef.current?.updateLighting(config);
  }, [config, isCard, status]);

  useEffect(() => {
    if (status !== 'ready') return;
    if (isCard && pooledCardOwnerToken !== ownerTokenRef.current) return;
    if (lastAppliedPayloadRef.current === payload) return;
    lastAppliedPayloadRef.current = payload;
    handleRef.current?.setPayload(payload);
  }, [isCard, payload, status]);

  useEffect(() => {
    if (status !== 'ready' || !hiddenDrawIds) return;
    if (isCard && pooledCardOwnerToken !== ownerTokenRef.current) return;
    handleRef.current?.setHiddenDrawIds(hiddenDrawIds);
  }, [hiddenDrawIds, isCard, status]);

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
