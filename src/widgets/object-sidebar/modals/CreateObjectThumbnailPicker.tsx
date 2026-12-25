import { useEffect, useRef, useState } from 'react';
import { convertFileSrc } from '@tauri-apps/api/core';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { ImageIcon, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { formatAppError } from '@/shared/lib/appError';
import { readClipboardRasterImage } from '@/shared/lib/imageClipboard';
import { toast } from '@/shared/ui/toast';

export type PendingThumbnail =
  | { kind: 'file'; source_path: string; previewSrc: string }
  | { kind: 'clipboard'; image_data: number[]; previewSrc: string }
  | { kind: 'url'; url: string; previewSrc: string };

interface CreateObjectThumbnailPickerProps {
  thumbnail: PendingThumbnail | null;
  onChange: (nextThumbnail: PendingThumbnail | null) => void;
}

export function CreateObjectThumbnailPicker({
  thumbnail,
  onChange,
}: CreateObjectThumbnailPickerProps) {
  const { t } = useTranslation(['objects']);
  const [thumbnailUrl, setThumbnailUrl] = useState('');
  const [failedPreviewSrc, setFailedPreviewSrc] = useState<string | null>(null);
  const blobUrlRef = useRef<string | null>(null);

  useEffect(() => {
    const nextBlobUrl = thumbnail?.kind === 'clipboard' ? thumbnail.previewSrc : null;
    if (blobUrlRef.current && blobUrlRef.current !== nextBlobUrl) {
      URL.revokeObjectURL(blobUrlRef.current);
    }
    blobUrlRef.current = nextBlobUrl;
  }, [thumbnail]);

  useEffect(
    () => () => {
      if (blobUrlRef.current) {
        URL.revokeObjectURL(blobUrlRef.current);
        blobUrlRef.current = null;
      }
    },
    [],
  );

  const selectThumbnailFile = async () => {
    try {
      const selected = await openDialog({
        multiple: false,
        filters: [{ name: 'Images', extensions: ['png', 'jpg', 'jpeg', 'webp'] }],
      });
      if (selected && typeof selected === 'string') {
        onChange({
          kind: 'file',
          source_path: selected,
          previewSrc: convertFileSrc(selected),
        });
      }
    } catch (error) {
      toast.error(t('create_modal.thumbnail.file_error', { error: formatAppError(error) }));
    }
  };

  const pasteThumbnail = async () => {
    try {
      const pasted = await readClipboardRasterImage();
      if (!pasted) {
        toast.warning(t('create_modal.thumbnail.no_clipboard_image'));
        return;
      }
      onChange({
        kind: 'clipboard',
        image_data: pasted.bytes,
        previewSrc: URL.createObjectURL(pasted.blob),
      });
    } catch (error) {
      toast.error(t('create_modal.thumbnail.paste_error', { error: formatAppError(error) }));
    }
  };

  const useThumbnailUrl = () => {
    const rawUrl = thumbnailUrl.trim();
    if (!rawUrl) return;
    try {
      const parsed = new URL(rawUrl);
      if (parsed.protocol !== 'https:') {
        toast.warning(t('create_modal.thumbnail.invalid_url'));
        return;
      }
      onChange({ kind: 'url', url: parsed.toString(), previewSrc: parsed.toString() });
      setThumbnailUrl('');
    } catch {
      toast.warning(t('create_modal.thumbnail.invalid_url'));
    }
  };

  return (
    <div className="form-control w-full gap-2">
      <label className="label py-1">
        <span className="label-text font-medium">{t('create_modal.thumbnail.label')}</span>
      </label>
      <div className="flex items-center gap-3 rounded-box border border-base-300 bg-base-200/30 p-3">
        <div className="flex h-16 w-16 shrink-0 items-center justify-center overflow-hidden rounded-box bg-base-300">
          {thumbnail && failedPreviewSrc !== thumbnail.previewSrc ? (
            <img
              src={thumbnail.previewSrc}
              alt={t('create_modal.thumbnail.alt')}
              className="h-full w-full object-cover"
              onError={() => setFailedPreviewSrc(thumbnail.previewSrc)}
            />
          ) : (
            <ImageIcon className="opacity-40" size={28} aria-hidden="true" />
          )}
        </div>
        <div className="flex min-w-0 flex-1 flex-wrap gap-2">
          <button type="button" className="btn btn-sm btn-outline" onClick={selectThumbnailFile}>
            {t('create_modal.thumbnail.select_file')}
          </button>
          <button type="button" className="btn btn-sm btn-outline" onClick={pasteThumbnail}>
            {t('create_modal.thumbnail.paste')}
          </button>
          {thumbnail && (
            <button
              type="button"
              className="btn btn-sm btn-ghost btn-square"
              onClick={() => onChange(null)}
              aria-label={t('create_modal.thumbnail.remove')}
              title={t('create_modal.thumbnail.remove')}
            >
              <X size={16} aria-hidden="true" />
            </button>
          )}
        </div>
      </div>
      <div className="join w-full">
        <input
          type="url"
          className="input input-bordered input-sm join-item min-w-0 flex-1"
          value={thumbnailUrl}
          placeholder={t('create_modal.thumbnail.url_placeholder')}
          aria-label={t('create_modal.thumbnail.url_placeholder')}
          onChange={(event) => setThumbnailUrl(event.target.value)}
        />
        <button
          type="button"
          className="btn btn-sm btn-outline join-item"
          onClick={useThumbnailUrl}
          disabled={!thumbnailUrl.trim()}
        >
          {t('create_modal.thumbnail.use_url')}
        </button>
      </div>
    </div>
  );
}
