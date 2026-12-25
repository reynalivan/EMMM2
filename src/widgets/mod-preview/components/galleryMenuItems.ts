import {
  ClipboardPaste,
  Crop,
  Eye,
  EyeOff,
  ImagePlus,
  Layers,
  Settings,
  Star,
  type LucideIcon,
} from 'lucide-react';

export interface GalleryVisibilityProps {
  showHiddenImages: boolean;
  hasHiddenImages: boolean;
  currentImageHidden: boolean;
  hasVisibleImages: boolean;
  onToggleShowHidden: () => void;
  onRestoreCurrent: () => void;
  onSetAsThumbnail?: () => void;
}

export interface GalleryMenuBuilderOptions extends GalleryVisibilityProps {
  canEdit: boolean;
  isMutating: boolean;
  hasImages: boolean;
  activePath: string | null;
  onPaste: () => void;
  onImport: () => void;
  onRequestRemoveCurrent: () => void;
  onRequestClearAll: () => void;
  onCropThumbnail?: () => void;
  onBatchCrop?: () => void;
  onConfigureCaptureDir?: () => void;
}

export interface GalleryMenuEntry {
  id: string;
  icon: LucideIcon;
  label: string;
  disabled: boolean;
  onSelect: () => void;
  separatorBefore?: boolean;
}

export function buildGalleryMenuEntries(
  t: (key: string) => string,
  {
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
  }: GalleryMenuBuilderOptions,
): GalleryMenuEntry[] {
  const entries: GalleryMenuEntry[] = [
    {
      id: 'paste',
      icon: ClipboardPaste,
      label: t('preview:gallery.menu.paste'),
      disabled: !canEdit || isMutating,
      onSelect: onPaste,
    },
    {
      id: 'import',
      icon: ImagePlus,
      label: t('preview:gallery.menu.import'),
      disabled: !canEdit || isMutating,
      onSelect: onImport,
    },
  ];
  if (onSetAsThumbnail) {
    entries.push({
      id: 'set-thumbnail',
      icon: Star,
      label: t('preview:gallery.menu.set_as_thumbnail'),
      disabled: !canEdit || !activePath || currentImageHidden || isMutating,
      onSelect: onSetAsThumbnail,
    });
  }
  if (onCropThumbnail) {
    entries.push({
      id: 'crop-thumbnail',
      icon: Crop,
      label: t('preview:gallery.crop_btn'),
      disabled: !canEdit || !hasImages || currentImageHidden || isMutating,
      onSelect: onCropThumbnail,
    });
  }
  if (onBatchCrop) {
    entries.push({
      id: 'batch-crop',
      icon: Layers,
      label: t('preview:batch_crop.title'),
      disabled: !canEdit || isMutating,
      onSelect: onBatchCrop,
    });
  }
  if (onConfigureCaptureDir) {
    entries.push({
      id: 'capture-dir',
      icon: Settings,
      label: t('preview:capture.configure_dir_tooltip'),
      disabled: false,
      onSelect: onConfigureCaptureDir,
    });
  }
  entries.push(
    {
      id: 'toggle-hidden',
      icon: showHiddenImages ? EyeOff : Eye,
      label: t(
        showHiddenImages ? 'preview:gallery.menu.hide_hidden' : 'preview:gallery.menu.show_hidden',
      ),
      disabled: !hasHiddenImages && !showHiddenImages,
      onSelect: onToggleShowHidden,
      separatorBefore: true,
    },
    {
      id: 'toggle-current-visibility',
      icon: currentImageHidden ? Eye : EyeOff,
      label: t(
        currentImageHidden
          ? 'preview:gallery.menu.restore_current'
          : 'preview:gallery.menu.remove_current',
      ),
      disabled: !canEdit || !activePath || isMutating,
      onSelect: currentImageHidden ? onRestoreCurrent : onRequestRemoveCurrent,
    },
    {
      id: 'clear-all',
      icon: EyeOff,
      label: t('preview:gallery.menu.clear_all'),
      disabled: !canEdit || !hasImages || !hasVisibleImages || isMutating,
      onSelect: onRequestClearAll,
    },
  );
  return entries;
}
