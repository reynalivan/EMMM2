import { useEffect, useRef, useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { File, Folder, Image } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { getFileUrl } from '@/shared/lib/utils';
import { formatBytes } from '@/shared/lib/utils/formatters';
import { stripDisabledPrefix } from '@/shared/lib/disabledPrefix';
import type { ImportItem, ImportSourcePreview } from '../../../shared/api/tauri/bindings.gen';

type Props = {
  item: ImportItem;
  disabled?: boolean;
  loadPreview?: (item: ImportItem) => Promise<ImportSourcePreview>;
  children: ReactNode;
};

const PREVIEW_ENTRY_LIMIT = 12;

export function ImportSourcePreviewCard({ children, disabled = false, item, loadPreview }: Props) {
  const { t } = useTranslation('match_wizard');
  const timer = useRef<number | null>(null);
  const hideTimer = useRef<number | null>(null);
  const requestSeqRef = useRef(0);
  const mountedRef = useRef(true);
  const [open, setOpen] = useState(false);
  const [loading, setLoading] = useState(false);
  const [preview, setPreview] = useState<ImportSourcePreview | null>(null);
  const [failedUrls, setFailedUrls] = useState<Set<string>>(() => new Set());
  const [prevCacheKey, setPrevCacheKey] = useState(
    `${item.id}:${item.analysisRevision}:${item.sourcePath}`,
  );
  const [prevDisabled, setPrevDisabled] = useState(disabled);
  const [position, setPosition] = useState<{
    left: number;
    top: number;
    container: HTMLElement | null;
  }>({ left: 24, top: 24, container: null });

  const cacheKey = `${item.id}:${item.analysisRevision}:${item.sourcePath}`;
  if (prevCacheKey !== cacheKey) {
    setPrevCacheKey(cacheKey);
    setOpen(false);
    setPreview(null);
    setLoading(false);
    setFailedUrls(new Set());
  }
  if (prevDisabled !== disabled) {
    setPrevDisabled(disabled);
    if (disabled) setOpen(false);
  }

  useEffect(() => {
    if (!disabled) return;
    requestSeqRef.current += 1;
    if (timer.current !== null) {
      window.clearTimeout(timer.current);
      timer.current = null;
    }
    if (hideTimer.current !== null) {
      window.clearTimeout(hideTimer.current);
      hideTimer.current = null;
    }
  }, [disabled]);

  useEffect(() => {
    mountedRef.current = true;
    requestSeqRef.current += 1;
    return () => {
      mountedRef.current = false;
      requestSeqRef.current += 1;
      if (timer.current !== null) {
        window.clearTimeout(timer.current);
        timer.current = null;
      }
      if (hideTimer.current !== null) {
        window.clearTimeout(hideTimer.current);
        hideTimer.current = null;
      }
    };
  }, [cacheKey]);

  const cancelHide = () => {
    if (hideTimer.current !== null) {
      window.clearTimeout(hideTimer.current);
      hideTimer.current = null;
    }
  };

  const show = (element: HTMLElement) => {
    if (disabled) return;
    cancelHide();
    if (open) return;
    if (timer.current !== null) window.clearTimeout(timer.current);
    const rect = element.getBoundingClientRect();
    const cardWidth = 384;
    const cardHeight = 420;
    const gap = 8;
    const fitsRight = window.innerWidth - rect.right >= cardWidth + gap;
    setPosition({
      left: fitsRight ? rect.right + gap : Math.max(12, rect.left - cardWidth - gap),
      top: Math.max(12, Math.min(rect.top, window.innerHeight - cardHeight - 12)),
      container: element.closest('dialog') ?? document.body,
    });
    const requestSeq = ++requestSeqRef.current;
    timer.current = window.setTimeout(() => {
      timer.current = null;
      if (!mountedRef.current || requestSeqRef.current !== requestSeq) {
        return;
      }
      setOpen(true);
      if (!preview && loadPreview) {
        setLoading(true);
        void loadPreview(item)
          .then((result) => {
            if (mountedRef.current && requestSeqRef.current === requestSeq) {
              setPreview(result);
            }
          })
          .catch(() => {
            if (mountedRef.current && requestSeqRef.current === requestSeq) {
              setPreview(null);
            }
          })
          .finally(() => {
            if (mountedRef.current && requestSeqRef.current === requestSeq) {
              setLoading(false);
            }
          });
      }
    }, 300);
  };

  const hide = () => {
    cancelHide();
    if (timer.current !== null) {
      window.clearTimeout(timer.current);
      timer.current = null;
    }
    hideTimer.current = window.setTimeout(() => {
      hideTimer.current = null;
      requestSeqRef.current += 1;
      if (mountedRef.current) setOpen(false);
    }, 180);
  };

  return (
    <div
      className="min-w-0"
      onMouseEnter={(event) => show(event.currentTarget)}
      onMouseLeave={hide}
      onFocus={(event) => show(event.currentTarget)}
      onBlur={hide}
    >
      {children}
      {!disabled &&
        open &&
        createPortal(
          <aside
            className="pointer-events-auto fixed z-[calc(var(--workspace-layer-modal)+1)] w-96 rounded-xl border border-base-300 bg-base-100 p-3 shadow-2xl"
            style={{ left: position.left, top: position.top }}
            onMouseEnter={cancelHide}
            onMouseLeave={hide}
          >
            <div className="flex gap-3">
              {preview?.thumbnailPath &&
              getFileUrl(preview.thumbnailPath) &&
              !failedUrls.has(preview.thumbnailPath) ? (
                <img
                  src={getFileUrl(preview.thumbnailPath)}
                  alt=""
                  decoding="async"
                  className="h-24 w-28 rounded-lg bg-base-300 object-cover"
                  onError={() => setFailedUrls((prev) => new Set(prev).add(preview.thumbnailPath!))}
                />
              ) : (
                <span className="grid h-24 w-28 place-items-center rounded-lg bg-base-300 text-base-content/25">
                  <Image size={28} aria-hidden="true" />
                </span>
              )}
              <div className="min-w-0 flex-1">
                <h4 className="truncate font-semibold">
                  {stripDisabledPrefix(item.plannedName) || item.plannedName}
                </h4>
                {loading ? (
                  <span className="loading loading-spinner loading-sm mt-5 text-primary" />
                ) : preview ? (
                  <p className="mt-2 text-xs text-base-content/55">
                    {t('source_preview.summary', {
                      folders: preview.folderCount,
                      files: preview.fileCount,
                      size: formatBytes(preview.totalSizeBytes),
                    })}
                  </p>
                ) : (
                  <p className="mt-2 text-xs text-base-content/55">
                    {t('source_preview.unavailable')}
                  </p>
                )}
              </div>
            </div>

            {preview && (
              <>
                <div className="mt-3 max-h-40 overflow-y-auto rounded-lg bg-base-200/70 p-2">
                  {preview.entries.slice(0, PREVIEW_ENTRY_LIMIT).map((entry) => (
                    <div
                      key={`${entry.kind}:${entry.relativePath}`}
                      className="flex items-center gap-1.5 truncate py-0.5 text-xs text-base-content/65"
                      style={{ paddingLeft: `${entry.depth * 10}px` }}
                    >
                      {entry.kind === 'folder' ? <Folder size={12} /> : <File size={12} />}
                      <span className="truncate">{entry.relativePath}</span>
                    </div>
                  ))}
                </div>
                {(preview.truncated || preview.entries.length > PREVIEW_ENTRY_LIMIT) && (
                  <p className="pt-1 text-[11px] text-base-content/40">
                    {t('source_preview.more')}
                  </p>
                )}
                {preview.imageThumbnails.length > 0 && (
                  <div className="mt-3 flex gap-2 overflow-x-auto pb-1">
                    {preview.imageThumbnails
                      .filter((path) => Boolean(getFileUrl(path)) && !failedUrls.has(path))
                      .map((path) => (
                        <img
                          key={path}
                          src={getFileUrl(path)}
                          alt=""
                          decoding="async"
                          className="h-14 w-16 rounded-md bg-base-300 object-cover"
                          onError={() => setFailedUrls((prev) => new Set(prev).add(path))}
                        />
                      ))}
                  </div>
                )}
              </>
            )}
          </aside>,
          position.container ?? document.body,
        )}
    </div>
  );
}
