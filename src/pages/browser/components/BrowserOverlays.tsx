import { createPortal } from 'react-dom';
import { AlertTriangle } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { BrowserBookmark } from '@/shared/api/tauri/bindings';
import ConfirmDialog from '@/shared/ui/components/ui/ConfirmDialog';
import { BookmarkEditorDialog } from './BookmarkEditorDialog';
import { BrowserDecodedTextDialog } from './BrowserDecodedTextDialog';
import { BrowserImagePreviewDialog } from './BrowserImagePreviewDialog';

export type ConfirmationRequest = {
  message: string;
  onConfirm: () => void | Promise<void>;
};

export function BrowserNavigationErrorOverlay({
  url,
  onRetry,
  onOpenExternally,
}: {
  url: string;
  onRetry: () => void;
  onOpenExternally: () => void;
}) {
  const { t } = useTranslation(['browser']);

  return (
    <div className="absolute inset-0 z-50 flex items-center justify-center bg-base-100 p-8">
      <div className="max-w-md text-center">
        <AlertTriangle className="mx-auto mb-4 text-warning" size={42} />
        <h2 className="text-lg font-semibold">{t('error.title')}</h2>
        <p className="mt-2 text-sm text-base-content/60">{t('error.description')}</p>
        <p className="mt-2 truncate font-mono text-xs text-base-content/50">{url}</p>
        <div className="mt-5 flex justify-center gap-2">
          <button className="btn btn-primary btn-sm" onClick={onRetry}>
            {t('error.retry')}
          </button>
          <button className="btn btn-ghost btn-sm" onClick={onOpenExternally}>
            {t('error.open_externally')}
          </button>
        </div>
      </div>
    </div>
  );
}

interface BrowserOverlaysProps {
  editingBookmark: BrowserBookmark | null;
  isSavingBookmark: boolean;
  onCloseBookmarkEditor: () => void;
  onSaveBookmark: (input: { id: string; url: string; title: string }) => Promise<boolean>;
  previewImageUrl: string | null;
  onCloseImagePreview: () => void;
  decodedText: string | null;
  onOpenDecodedLink: (url: string) => void;
  onCloseDecodedText: () => void;
  confirmation: ConfirmationRequest | null;
  onCancelConfirmation: () => void;
  onConfirmAction: () => void;
}

export function BrowserOverlays({
  editingBookmark,
  isSavingBookmark,
  onCloseBookmarkEditor,
  onSaveBookmark,
  previewImageUrl,
  onCloseImagePreview,
  decodedText,
  onOpenDecodedLink,
  onCloseDecodedText,
  confirmation,
  onCancelConfirmation,
  onConfirmAction,
}: BrowserOverlaysProps) {
  const { t } = useTranslation(['browser']);

  return (
    <>
      {createPortal(
        <>
          <BookmarkEditorDialog
            bookmark={editingBookmark}
            isSaving={isSavingBookmark}
            onClose={onCloseBookmarkEditor}
            onSave={onSaveBookmark}
          />
          <BrowserImagePreviewDialog imageUrl={previewImageUrl} onClose={onCloseImagePreview} />
          <BrowserDecodedTextDialog
            decodedText={decodedText}
            onOpenLink={onOpenDecodedLink}
            onClose={onCloseDecodedText}
          />
        </>,
        document.body,
      )}
      <ConfirmDialog
        open={confirmation !== null}
        title={t('tabs.confirm_action')}
        message={confirmation?.message ?? ''}
        danger
        onCancel={onCancelConfirmation}
        onConfirm={onConfirmAction}
      />
    </>
  );
}
