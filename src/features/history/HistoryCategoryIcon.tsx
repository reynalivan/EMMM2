import type { ComponentType } from 'react';
import {
  Archive,
  Download,
  FolderInput,
  Layers,
  Pencil,
  Tag,
  ToggleLeft,
  Trash2,
  Wrench,
} from 'lucide-react';
import type { HistoryCategory } from '@/shared/api/tauri/bindings';

const CATEGORY_ICONS: Record<
  HistoryCategory,
  ComponentType<{ size?: number; className?: string }>
> = {
  move: FolderInput,
  toggle: ToggleLeft,
  collection: Layers,
  classification: Tag,
  import: Download,
  delete: Trash2,
  rename: Pencil,
  tooling: Wrench,
  backup: Archive,
};

export function HistoryCategoryIcon({
  category,
  status,
  size = 15,
  boxClassName = 'h-8 w-8 rounded-lg',
}: {
  category: HistoryCategory;
  status?: string;
  size?: number;
  boxClassName?: string;
}) {
  const Icon = CATEGORY_ICONS[category] ?? Wrench;
  const tone =
    category === 'delete'
      ? 'bg-error/10 text-error'
      : status === 'undone'
        ? 'bg-base-200 text-base-content/45'
        : 'bg-primary/10 text-primary';

  return (
    <span className={`flex shrink-0 items-center justify-center ${boxClassName} ${tone}`}>
      <Icon size={size} aria-hidden="true" />
    </span>
  );
}
