import { useEffect, useState } from 'react';
import { convertFileSrc } from '@tauri-apps/api/core';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { ImageIcon, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { formatAppError } from '@/shared/lib/appError';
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

  useEffect(
    () => () => {
      if (thumbnail?.kind === 'clipboard') {
        URL.revokeObjectURL(thumbnail.previewSrc);
      }
    },
    [thumbnail],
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
      const clipboardItems = await navigator.clipboard.read();
      for (const item of clipboardItems) {
        const imageType = item.types.find((type) => type.startsWith('image/'));
        if (!imageType) continue;
        const image = await item.getType(imageType);
        onChange({
          kind: 'clipboard',
          image_data: Array.from(new Uint8Array(await image.arrayBuffer())),
          previewSrc: URL.createObjectURL(image),
        });
        return;
      }
      toast.warning(t('create_modal.thumbnail.no_clipboard_image'));
    } catch (error) {
      toast.error(t('create_modal.thumbnail.paste_error', { error: formatAppError(error) }));
    }
  };

  const useThumbnailUrl = () => {
    const url = thumbnailUrl.trim();
    if (!url) return;
    onChange({ kind: 'url', url, previewSrc: url });
    setThumbnailUrl('');
  };

  return (
    <div className="form-control w-full gap-2">
      <label className="label py-1">
        <span className="label-text font-medium">{t('create_modal.thumbnail.label')}</span>
      </label>
      <div className="flex items-center gap-3 rounded-box border border-base-300 bg-base-200/30 p-3">
        <div className="flex h-16 w-16 shrink-0 items-center justify-center overflow-hidden rounded-box bg-base-300">
          {thumbnail ? (
            <img
              src={thumbnail.previewSrc}
              alt={t('create_modal.thumbnail.alt')}
              className="h-full w-full object-cover"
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
