import {
  Trash2,
  Pin,
  PinOff,
  Power,
  PowerOff,
  TagIcon,
  Tags,
  Sparkles,
  Star,
  StarOff,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import SharedBulkActionBar from '../../../shared/ui/components/ui/BulkActionBar';

interface ObjectBulkActionBarProps {
  count: number;
  onDelete: () => void;
  onPin: (pin: boolean) => void;
  onEnable: () => void;
  onDisable: () => void;
  onAddTags: () => void;
  onRemoveTags: () => void;
  onClassifyMatch: () => void;
  onFavorite: (fav: boolean) => void;
  onMarkSafe: (safe: boolean) => void;
  onClear: () => void;
  mutationsDisabled?: boolean;
  toggleDisabled?: boolean;
}

export default function ObjectBulkActionBar({
  count,
  onDelete,
  onPin,
  onEnable,
  onDisable,
  onAddTags,
  onRemoveTags,
  onClassifyMatch,
  onFavorite,
  onMarkSafe,
  onClear,
  mutationsDisabled = false,
  toggleDisabled = mutationsDisabled,
}: ObjectBulkActionBarProps) {
  const { t } = useTranslation(['objects']);

  return (
    <SharedBulkActionBar
      variant="inline"
      count={count}
      onClear={onClear}
      onMarkSafe={onMarkSafe}
      mutationsDisabled={mutationsDisabled}
      toggleDisabled={toggleDisabled}
      labels={{
        clear: t('bulk.clear_selection'),
        count: t('bulk.selected_count', { count }),
        safe: t('bulk.mark_safe'),
        unsafe: t('bulk.mark_unsafe'),
        more: t('bulk.more_actions'),
      }}
      iconActions={[
        { icon: Pin, label: t('bulk.pin_selected'), onClick: () => onPin(true) },
        { icon: Star, label: t('bulk.favorite'), onClick: () => onFavorite(true) },
      ]}
      dropdownActions={[
        { icon: PinOff, label: t('bulk.unpin'), onClick: () => onPin(false) },
        {
          icon: Power,
          label: t('bulk.enable'),
          onClick: onEnable,
          disabled: toggleDisabled,
          dividerBefore: true,
        },
        { icon: PowerOff, label: t('bulk.disable'), onClick: onDisable, disabled: toggleDisabled },
        {
          icon: Sparkles,
          label: t('bulk.classify_match'),
          onClick: onClassifyMatch,
          dividerBefore: true,
        },
        { icon: StarOff, label: t('bulk.unfavorite'), onClick: () => onFavorite(false) },
        { icon: TagIcon, label: t('bulk.add_tags'), onClick: onAddTags, dividerBefore: true },
        {
          icon: Tags,
          label: t('bulk.remove_tags'),
          onClick: onRemoveTags,
        },
        {
          icon: Trash2,
          label: t('bulk.delete_selected'),
          onClick: onDelete,
          dividerBefore: true,
        },
      ]}
    />
  );
}
