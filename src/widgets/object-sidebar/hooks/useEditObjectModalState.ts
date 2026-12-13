import { convertFileSrc } from '@tauri-apps/api/core';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { useEffect, useMemo, useRef, useState } from 'react';
import type { FilterDef, ModFolder, ObjectSummary } from '@/entities/game-object';
import { useActiveGame } from '@/entities/game';
import { useEditObjectForm } from './useEditObjectForm';
import { useMasterDbSync, type DbEntryFull } from './useMasterDbSync';
import { useGameSchema } from './useObjectQueries';

export function useEditObjectModalState(
  open: boolean,
  object: ObjectSummary | ModFolder | null,
  onClose: () => void,
) {
  const { activeGame } = useActiveGame();
  const { data: gameSchema } = useGameSchema();

  const [selectedThumbnailPath, setSelectedThumbnailPath] = useState<string | null>(null);
  const [thumbnailAction, setThumbnailAction] = useState<'keep' | 'update' | 'delete'>('keep');
  const [selectedSyncEntry, setSelectedSyncEntry] = useState<DbEntryFull | null>(null);

  const {
    form,
    form: { setValue, watch },
    isPending,
    isLoadingDetails,
    handleSubmit,
    isFolder,
    isObject,
  } = useEditObjectForm(open, object, onClose, selectedThumbnailPath, thumbnailAction);

  const activeTab: 'manual' | 'auto' = watch('is_auto_sync') ? 'auto' : 'manual';
  const originalName = object?.name || '';
  const objectType = watch('object_type');

  const {
    setIsSyncMode,
    dbSearch,
    setDbSearch,
    isDbOpen,
    setIsDbOpen,
    dbOptions,
    suggestions,
    isLoading,
    error,
  } = useMasterDbSync(objectType, originalName);

  const searchContainerRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    function handleClickOutside(event: MouseEvent) {
      if (
        searchContainerRef.current &&
        !searchContainerRef.current.contains(event.target as Node)
      ) {
        setIsDbOpen(false);
      }
    }
    document.addEventListener('mousedown', handleClickOutside);
    return () => {
      document.removeEventListener('mousedown', handleClickOutside);
    };
  }, [setIsDbOpen]);

  useEffect(() => {
    if (open && object) {
      const t = setTimeout(() => {
        setSelectedThumbnailPath(null);
        setThumbnailAction('keep');
        setIsDbOpen(false);
      }, 0);
      return () => clearTimeout(t);
    }
  }, [open, object, setIsDbOpen]);

  const initializedObjectId = useRef<string | null>(null);
  useEffect(() => {
    if (open && object && !isLoadingDetails) {
      const objId = isFolder ? (object as ModFolder).path : (object as ObjectSummary).id;
      if (initializedObjectId.current !== objId) {
        initializedObjectId.current = objId;
        const t = setTimeout(() => {
          setDbSearch(form.getValues('is_auto_sync') ? form.getValues('name') : '');
        }, 0);
        return () => clearTimeout(t);
      }
    } else if (!open) {
      initializedObjectId.current = null;
      const t = setTimeout(() => setSelectedSyncEntry(null), 0);
      return () => clearTimeout(t);
    }
  }, [open, object, isLoadingDetails, isFolder, form, setDbSearch]);

  useEffect(() => {
    if (open && activeTab === 'auto' && dbOptions.length > 0 && !selectedSyncEntry) {
      const defaultName = form.getValues('name');
      if (defaultName) {
        const exactMatch = dbOptions.find((e) => e.name === defaultName);
        if (exactMatch) {
          const t = setTimeout(() => {
            setSelectedSyncEntry(exactMatch);
            setDbSearch(exactMatch.name);
          }, 0);
          return () => clearTimeout(t);
        }
      }
    }
  }, [open, activeTab, dbOptions, selectedSyncEntry, form, setDbSearch]);

  useEffect(() => {
    setIsSyncMode(activeTab === 'auto');
  }, [activeTab, setIsSyncMode]);

  const handleTabSwitch = (type: 'manual' | 'auto') => {
    if (type === 'manual') {
      setValue('is_auto_sync', false);
      setIsDbOpen(false);
    } else {
      setValue('is_auto_sync', true);
      setIsDbOpen(false);
      if (!selectedSyncEntry) {
        setDbSearch(form.getValues('name') || '');
      }
    }
  };

  const categoryFilters: FilterDef[] = useMemo(() => {
    if (!gameSchema || !objectType) return [];
    const cat = gameSchema.categories.find((c) => c.name === objectType);
    return cat?.filters ?? [];
  }, [gameSchema, objectType]);

  const handleDbSelect = (entry: DbEntryFull) => {
    setSelectedSyncEntry(entry);
    setDbSearch(entry.name);
    setIsDbOpen(false);
    setValue('name', entry.name);

    if (entry.object_type) {
      setValue('object_type', entry.object_type);
    }

    if (entry.metadata) {
      const meta: Record<string, unknown> = {};
      Object.entries(entry.metadata).forEach(([k, v]) => {
        meta[k] = v;
      });
      setValue('metadata', meta);
    }

    if (entry.thumbnail_path) {
      setSelectedThumbnailPath(entry.thumbnail_path);
      setThumbnailAction('update');
    }
  };

  const existingThumbnail = isFolder
    ? (object as ModFolder).thumbnail_path
    : isObject
      ? (object as ObjectSummary).thumbnail_path
      : null;

  const displayThumbnail = useMemo(() => {
    if (thumbnailAction === 'delete') return null;
    if (thumbnailAction === 'update' && selectedThumbnailPath) {
      try {
        return convertFileSrc(selectedThumbnailPath);
      } catch {
        return `asset://${selectedThumbnailPath}`;
      }
    }
    if (thumbnailAction === 'keep' && existingThumbnail) {
      try {
        return convertFileSrc(existingThumbnail);
      } catch {
        return `asset://${existingThumbnail}`;
      }
    }
    return null;
  }, [thumbnailAction, selectedThumbnailPath, existingThumbnail]);

  const handleThumbnailClick = async () => {
    try {
      const selected = await openDialog({
        multiple: false,
        filters: [{ name: 'Images', extensions: ['png', 'jpg', 'jpeg', 'webp'] }],
      });

      if (selected && typeof selected === 'string') {
        setSelectedThumbnailPath(selected);
        setThumbnailAction('update');
      }
    } catch (err) {
      console.error('Failed to select image', err);
    }
  };

  const handleDeleteThumbnail = () => {
    setThumbnailAction('delete');
    setSelectedThumbnailPath(null);
  };

  return {
    activeGame,
    gameSchema,
    form,
    isPending,
    isLoadingDetails,
    handleSubmit,
    isObject,
    activeTab,
    originalName,
    selectedThumbnailPath,
    thumbnailAction,
    selectedSyncEntry,
    dbSearch,
    setDbSearch,
    isDbOpen,
    setIsDbOpen,
    dbOptions,
    suggestions,
    isLoading,
    error,
    searchContainerRef,
    categoryFilters,
    displayThumbnail,
    handleTabSwitch,
    handleDbSelect,
    handleThumbnailClick,
    handleDeleteThumbnail,
  };
}
