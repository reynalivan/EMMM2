import { useCallback, useEffect, useRef, useState } from 'react';
import {
  AlertCircle,
  CheckCircle2,
  ClipboardPaste,
  Download,
  ExternalLink,
  ImageOff,
  Loader2,
  PackagePlus,
  RotateCcw,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import type { DiscoverModDetailDto, ModpackSharePayload } from '@/shared/api/tauri/bindings.gen';
import { formatAppError } from '@/shared/lib/appError';
import { AppModal } from '@/shared/ui/components/ui/AppModal';

const AUTO_PREVIEW_LIMIT = 6;

interface ModPreviewState {
  status: 'loading' | 'ready' | 'error';
  detail?: DiscoverModDetailDto;
}

interface ImportShareCodeModalProps {
  open: boolean;
  activeGameId?: string | null;
  activeGameType?: string | null;
  knownGbIds?: ReadonlySet<number>;
  initialCode?: string;
  onCodeChange?: (code: string) => void;
  onInstallMissing?: (modIds: number[]) => void;
  onClose: () => void;
  onOpenModId: (gbItemId: number) => void;
}

export function ImportShareCodeModal({
  open,
  activeGameId = null,
  activeGameType = null,
  knownGbIds,
  initialCode = '',
  onCodeChange,
  onInstallMissing,
  onClose,
  onOpenModId,
}: ImportShareCodeModalProps) {
  const { t } = useTranslation(['collections', 'common']);
  const [codeInput, setCodeInput] = useState(initialCode);
  const [decoded, setDecoded] = useState<ModpackSharePayload | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [isDecoding, setIsDecoding] = useState(false);
  const [previews, setPreviews] = useState<Record<number, ModPreviewState>>({});
  const [loadingRemaining, setLoadingRemaining] = useState(false);
  const previewCancelRef = useRef(false);
  const requestIdRef = useRef(0);

  const loadPreviewsSequentially = useCallback(async (ids: number[]) => {
    if (typeof commands.discoverGetModDetail !== 'function' || ids.length === 0) return;
    for (const id of ids) {
      if (previewCancelRef.current) return;
      setPreviews((prev) => (prev[id] ? prev : { ...prev, [id]: { status: 'loading' } }));
      try {
        const detail = await commands.discoverGetModDetail(id);
        if (previewCancelRef.current) return;
        setPreviews((prev) => ({ ...prev, [id]: { status: 'ready', detail } }));
      } catch {
        if (previewCancelRef.current) return;
        setPreviews((prev) => ({ ...prev, [id]: { status: 'error' } }));
      }
    }
  }, []);

  const runPreview = useCallback(
    async (rawCode: string) => {
      const trimmed = rawCode.trim();
      if (!trimmed) return;
      const requestId = ++requestIdRef.current;
      previewCancelRef.current = true;
      setIsDecoding(true);
      setError(null);
      setDecoded(null);
      setPreviews({});
      try {
        const payload = await commands.decodeModpackShareCode(trimmed);
        if (requestIdRef.current !== requestId) return;
        setDecoded(payload);
        onCodeChange?.(trimmed);
        previewCancelRef.current = false;
        void loadPreviewsSequentially(payload.ids.slice(0, AUTO_PREVIEW_LIMIT));
      } catch (err) {
        if (requestIdRef.current !== requestId) return;
        setError(formatAppError(err));
      } finally {
        if (requestIdRef.current === requestId) {
          setIsDecoding(false);
        }
      }
    },
    [loadPreviewsSequentially, onCodeChange],
  );

  useEffect(() => {
    if (!open) {
      requestIdRef.current += 1;
      previewCancelRef.current = true;
      setIsDecoding(false);
      return;
    }
    previewCancelRef.current = false;
    setError(null);
    setCodeInput(initialCode);
    if (initialCode.trim().startsWith('EMMM1:')) {
      void runPreview(initialCode);
    } else {
      requestIdRef.current += 1;
      setIsDecoding(false);
      setDecoded(null);
      setPreviews({});
    }
    return () => {
      requestIdRef.current += 1;
      previewCancelRef.current = true;
    };
  }, [open, initialCode, runPreview]);

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.stopPropagation();
        onClose();
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [open, onClose]);

  if (!open) return null;

  const handlePasteClipboard = async () => {
    try {
      const text = await navigator.clipboard.readText();
      if (!text.trim()) return;
      const trimmed = text.trim();
      setCodeInput(trimmed);
      if (trimmed.startsWith('EMMM1:')) {
        void runPreview(trimmed);
      } else {
        requestIdRef.current += 1;
        previewCancelRef.current = true;
        setIsDecoding(false);
        setDecoded(null);
        setPreviews({});
      }
    } catch {
      // Clipboard API unavailable or permission denied; manual paste still works.
    }
  };

  const handleClear = () => {
    requestIdRef.current += 1;
    previewCancelRef.current = true;
    setIsDecoding(false);
    setCodeInput('');
    setDecoded(null);
    setError(null);
    setPreviews({});
    onCodeChange?.('');
  };

  const handleLoadRemaining = async () => {
    if (!decoded || loadingRemaining) return;
    const remaining = decoded.ids.filter((id) => !previews[id]);
    if (remaining.length === 0) return;
    setLoadingRemaining(true);
    try {
      await loadPreviewsSequentially(remaining);
    } finally {
      setLoadingRemaining(false);
    }
  };

  const missingIds = decoded
    ? decoded.ids.filter((id) => !knownGbIds?.has(id) && previews[id]?.status !== 'error')
    : [];
  const remainingUnloadedCount = decoded ? decoded.ids.filter((id) => !previews[id]).length : 0;

  return (
    <AppModal
      open={open}
      size="sm"
      portalTarget="body"
      onClose={onClose}
      ariaLabel={t('collections:share_import.title', 'Import Mod List')}
      title={
        <span
          id="import-share-code-title"
          className="flex items-center gap-2 text-base font-semibold"
        >
          <PackagePlus size={18} className="text-primary" aria-hidden="true" />
          <span>{t('collections:share_import.title', 'Import Mod List')}</span>
        </span>
      }
      description={t(
        'collections:share_import.desc',
        'Paste a share code from Collections to preview and open its mods.',
      )}
      footer={
        <>
          <div>
            {decoded && onInstallMissing && missingIds.length > 0 && (
              <button
                type="button"
                className="btn btn-outline btn-primary btn-xs gap-1.5"
                onClick={() => {
                  onInstallMissing(missingIds);
                  onClose();
                }}
              >
                <Download size={12} aria-hidden="true" />
                <span>
                  {t('collections:share_import.install_missing', {
                    count: missingIds.length,
                    defaultValue: `Install Missing (${missingIds.length})`,
                  })}
                </span>
              </button>
            )}
          </div>
          <div className="flex items-center gap-2">
            <button type="button" className="btn btn-ghost btn-xs" onClick={onClose}>
              {t('common:actions.close', 'Close')}
            </button>
            <button
              type="button"
              className="btn btn-primary btn-xs"
              disabled={isDecoding || !codeInput.trim()}
              onClick={() => void runPreview(codeInput)}
            >
              {isDecoding
                ? t('collections:share_import.decoding', 'Loading…')
                : t('collections:share_import.decode', 'Preview Mods')}
            </button>
          </div>
        </>
      }
    >
      {!decoded && (
        <div className="space-y-2">
          <div className="flex items-center justify-end gap-1.5">
            {typeof navigator !== 'undefined' &&
              typeof navigator.clipboard?.readText === 'function' && (
                <button
                  type="button"
                  onClick={() => void handlePasteClipboard()}
                  className="btn btn-ghost btn-xs gap-1 border border-base-content/10"
                >
                  <ClipboardPaste className="h-3 w-3" aria-hidden="true" />
                  <span>{t('collections:share_import.paste', 'Paste')}</span>
                </button>
              )}
            {codeInput && (
              <button
                type="button"
                onClick={handleClear}
                className="btn btn-ghost btn-xs gap-1 text-base-content/70"
              >
                <RotateCcw className="h-3 w-3" aria-hidden="true" />
                <span>{t('collections:share_import.reset', 'Clear')}</span>
              </button>
            )}
          </div>
          <textarea
            className="textarea textarea-bordered w-full font-mono text-xs"
            rows={3}
            placeholder={t('collections:share_import.placeholder', 'Paste share code here...')}
            aria-label={t('collections:share_import.placeholder', 'Paste share code here...')}
            value={codeInput}
            onChange={(event) => setCodeInput(event.target.value)}
            onPaste={(event) => {
              const pasted = event.clipboardData?.getData('text')?.trim() ?? '';
              if (pasted.startsWith('EMMM1:')) {
                event.preventDefault();
                setCodeInput(pasted);
                void runPreview(pasted);
              }
            }}
          />
        </div>
      )}

      {error && (
        <div className="alert alert-error mt-3 py-2 text-xs" role="alert">
          <AlertCircle className="h-4 w-4 shrink-0" aria-hidden="true" />
          <span>{error}</span>
        </div>
      )}

      {decoded && (
        <div className="mt-3 space-y-2.5 rounded-lg border border-base-content/10 bg-base-200/45 p-3">
          {(() => {
            const target = decoded.g.trim().toLowerCase();
            const matchesId = activeGameId && activeGameId.trim().toLowerCase() === target;
            const matchesType = activeGameType && activeGameType.trim().toLowerCase() === target;
            const isMismatch = Boolean(
              (activeGameId || activeGameType) && !matchesId && !matchesType,
            );
            return isMismatch ? (
              <div className="alert alert-warning py-1.5 text-xs" role="status">
                <span>
                  {t('collections:share_import.game_mismatch', {
                    codeGame: decoded.g,
                    activeGame: activeGameId ?? activeGameType ?? '',
                    defaultValue: `This share code targets "${decoded.g}", which differs from the active game.`,
                  })}
                </span>
              </div>
            ) : null;
          })()}

          <div className="flex flex-wrap items-center justify-between gap-2">
            <p className="text-xs font-medium text-base-content">
              {t('collections:share_import.decoded_summary', {
                game: decoded.g,
                count: decoded.ids.length,
                defaultValue: `${decoded.ids.length} mod(s) for ${decoded.g}`,
              })}
            </p>
            <div className="flex items-center gap-1.5">
              {remainingUnloadedCount > 0 &&
                typeof commands.discoverGetModDetail === 'function' && (
                  <button
                    type="button"
                    disabled={loadingRemaining}
                    onClick={() => void handleLoadRemaining()}
                    className="btn btn-ghost btn-xs gap-1 text-[11px] text-primary"
                  >
                    {loadingRemaining && (
                      <Loader2 className="h-3 w-3 animate-spin" aria-hidden="true" />
                    )}
                    <span>
                      {t('collections:share_import.load_remaining', {
                        count: remainingUnloadedCount,
                        defaultValue: `Load info (${remainingUnloadedCount})`,
                      })}
                    </span>
                  </button>
                )}
              <button
                type="button"
                onClick={handleClear}
                className="btn btn-ghost btn-xs gap-1 text-base-content/65"
              >
                <RotateCcw className="h-3 w-3" aria-hidden="true" />
                <span>{t('collections:share_import.reset', 'Clear')}</span>
              </button>
            </div>
          </div>

          <ul className="custom-scrollbar max-h-60 space-y-1.5 overflow-y-auto pr-0.5 text-xs">
            {decoded.ids.map((id) => {
              const preview = previews[id];
              const isInstalled = Boolean(knownGbIds?.has(id));
              const detail = preview?.detail;
              const thumb = detail?.thumbnail_url ?? detail?.images?.[0] ?? null;

              return (
                <li
                  key={id}
                  className="flex items-center justify-between gap-2.5 rounded-lg border border-base-content/10 bg-base-100 p-2"
                >
                  <div className="flex min-w-0 flex-1 items-center gap-2.5">
                    <div className="flex h-9 w-12 shrink-0 items-center justify-center overflow-hidden rounded bg-base-200 text-base-content/50">
                      {thumb ? (
                        <img
                          src={thumb}
                          alt=""
                          loading="lazy"
                          className="h-full w-full object-cover"
                        />
                      ) : preview?.status === 'loading' ? (
                        <Loader2
                          className="h-3.5 w-3.5 animate-spin text-primary"
                          aria-hidden="true"
                        />
                      ) : (
                        <ImageOff className="h-3.5 w-3.5" aria-hidden="true" />
                      )}
                    </div>
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-1.5">
                        <span className="truncate font-medium text-base-content">
                          {detail?.name ?? `#${id}`}
                        </span>
                        {isInstalled ? (
                          <span className="badge badge-xs badge-success gap-0.5 shrink-0">
                            <CheckCircle2 className="h-2.5 w-2.5" aria-hidden="true" />
                            {t('collections:share_import.installed', 'Installed')}
                          </span>
                        ) : preview?.status === 'error' ? (
                          <span className="badge badge-xs badge-error shrink-0">
                            {t('collections:share_import.unavailable', 'Unavailable')}
                          </span>
                        ) : null}
                      </div>
                      <div className="truncate text-[11px] text-base-content/65 tabular-nums">
                        {detail?.author_name
                          ? `${detail.author_name} (#${id})`
                          : preview?.status === 'loading'
                            ? t('collections:share_import.loading_info', 'Loading mod info...')
                            : `#${id}`}
                      </div>
                    </div>
                  </div>

                  <button
                    type="button"
                    className="btn btn-ghost btn-xs shrink-0 gap-1"
                    onClick={() => {
                      onOpenModId(id);
                      onClose();
                    }}
                  >
                    <ExternalLink size={12} aria-hidden="true" />
                    <span>{t('collections:share_import.open_in_discover', 'View')}</span>
                  </button>
                </li>
              );
            })}
          </ul>
        </div>
      )}
    </AppModal>
  );
}
