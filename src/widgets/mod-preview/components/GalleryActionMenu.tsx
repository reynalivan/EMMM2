import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { useTranslation } from 'react-i18next';
import { Ellipsis } from 'lucide-react';
import { LiquidSurface } from '@/shared/ui/liquid';
import { buildGalleryMenuEntries, type GalleryVisibilityProps } from './galleryMenuItems';

interface GalleryActionMenuProps extends GalleryVisibilityProps {
  canEdit: boolean;
  isMutating: boolean;
  hasImages: boolean;
  activePath: string | null;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
  onPaste: () => void;
  onImport: () => void;
  onRequestRemoveCurrent: () => void;
  onRequestClearAll: () => void;
  onCropThumbnail?: () => void;
  onBatchCrop?: () => void;
  onConfigureCaptureDir?: () => void;
}

export function GalleryActionMenu({
  canEdit,
  isMutating,
  hasImages,
  activePath,
  isOpen,
  onOpenChange,
  onPaste,
  onImport,
  onRequestRemoveCurrent,
  onRequestClearAll,
  showHiddenImages,
  hasHiddenImages,
  currentImageHidden,
  hasVisibleImages,
  onToggleShowHidden,
  onRestoreCurrent,
  onSetAsThumbnail,
  onCropThumbnail,
  onBatchCrop,
  onConfigureCaptureDir,
}: GalleryActionMenuProps) {
  const { t } = useTranslation(['preview']);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const [menuPosition, setMenuPosition] = useState({ top: 0, left: 0 });
  const runAction = (action: () => void) => {
    onOpenChange(false);
    action();
  };
  const actionClassName =
    'flex w-full items-center gap-2 whitespace-nowrap rounded-md px-3 py-2 text-left text-sm text-base-content transition-colors hover:bg-base-content/8 focus-visible:bg-base-content/8 disabled:pointer-events-none disabled:opacity-40';

  const entries = buildGalleryMenuEntries(t, {
    canEdit,
    isMutating,
    hasImages,
    activePath,
    onPaste,
    onImport,
    onRequestRemoveCurrent,
    onRequestClearAll,
    showHiddenImages,
    hasHiddenImages,
    currentImageHidden,
    hasVisibleImages,
    onToggleShowHidden,
    onRestoreCurrent,
    onSetAsThumbnail,
    onCropThumbnail,
    onBatchCrop,
    onConfigureCaptureDir,
  });

  useLayoutEffect(() => {
    if (!isOpen) return;

    const updatePosition = () => {
      const trigger = triggerRef.current;
      if (!trigger) return;

      const rect = trigger.getBoundingClientRect();
      const menuWidth = Math.min(288, window.innerWidth - 16);
      setMenuPosition({
        top: rect.bottom + 8,
        left: Math.max(8, Math.min(rect.right - menuWidth, window.innerWidth - menuWidth - 8)),
      });
    };

    updatePosition();
    window.addEventListener('resize', updatePosition);
    window.addEventListener('scroll', updatePosition, true);
    return () => {
      window.removeEventListener('resize', updatePosition);
      window.removeEventListener('scroll', updatePosition, true);
    };
  }, [isOpen]);

  useEffect(() => {
    if (!isOpen) return;

    const closeOnOutsidePress = (event: PointerEvent) => {
      const target = event.target as Node;
      if (triggerRef.current?.contains(target) || menuRef.current?.contains(target)) return;
      onOpenChange(false);
    };
    const closeOnEscape = (event: KeyboardEvent) => {
      if (event.key === 'Escape') onOpenChange(false);
    };

    document.addEventListener('pointerdown', closeOnOutsidePress);
    window.addEventListener('keydown', closeOnEscape);
    return () => {
      document.removeEventListener('pointerdown', closeOnOutsidePress);
      window.removeEventListener('keydown', closeOnEscape);
    };
  }, [isOpen, onOpenChange]);

  return (
    <>
      <button
        ref={triggerRef}
        type="button"
        className="glass-surface btn btn-circle btn-sm absolute right-2 top-2 z-10 text-base-content shadow-sm hover:border-primary hover:bg-primary hover:text-primary-content"
        aria-label={t('preview:gallery.actions_label')}
        title={t('preview:gallery.actions_label')}
        aria-expanded={isOpen}
        onClick={() => onOpenChange(!isOpen)}
      >
        <Ellipsis size={18} />
      </button>
      {isOpen &&
        createPortal(
          <div
            ref={menuRef}
            data-testid="gallery-action-menu"
            className="fixed z-[var(--workspace-layer-popover)]"
            style={{
              top: menuPosition.top,
              left: menuPosition.left,
              width: 'min(18rem, calc(100vw - 1rem))',
            }}
          >
            <LiquidSurface liquidRole="overlay" className="w-full rounded-lg shadow-xl">
              <ul
                role="menu"
                className="menu w-full p-1"
                aria-label={t('preview:gallery.actions_label')}
              >
                {entries.flatMap((entry) => {
                  const Icon = entry.icon;
                  const item = (
                    <li key={entry.id}>
                      <button
                        type="button"
                        role="menuitem"
                        className={actionClassName}
                        disabled={entry.disabled}
                        onClick={() => runAction(entry.onSelect)}
                      >
                        <Icon size={16} className="text-base-content/70" />
                        {entry.label}
                      </button>
                    </li>
                  );
                  return entry.separatorBefore
                    ? [
                        <li
                          key={`${entry.id}-sep`}
                          className="my-1 h-px bg-base-content/10"
                          role="separator"
                        />,
                        item,
                      ]
                    : [item];
                })}
              </ul>
            </LiquidSurface>
          </div>,
          document.body,
        )}
    </>
  );
}
