import { FolderOpen, Layers } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useAppStore } from '@/app/store';
import { ModMergerModal } from '@/features/mod-merger';
import { SettingsSection } from '../SettingsLayout';

interface ModMergerSectionProps {
  gameId: string | null;
}

export function ModMergerSection({ gameId }: ModMergerSectionProps) {
  const { t } = useTranslation(['settings']);
  const [open, setOpen] = useState(false);

  return (
    <SettingsSection
      id="mod-merger-heading"
      title={t('settings:maintenance.mod_merger.title')}
      description={t('settings:maintenance.mod_merger.desc')}
      action={
        <div className="flex shrink-0 flex-wrap items-center gap-2">
          <button
            type="button"
            className="btn btn-ghost btn-sm gap-1.5 whitespace-nowrap"
            onClick={() => useAppStore.getState().setWorkspaceView('mods')}
          >
            <FolderOpen size={14} aria-hidden="true" />
            {t('settings:maintenance.mod_merger.open_mods')}
          </button>
          <button
            type="button"
            className="btn btn-outline btn-sm gap-1.5 whitespace-nowrap"
            disabled={!gameId}
            onClick={() => setOpen(true)}
          >
            <Layers size={14} aria-hidden="true" />
            {t('settings:maintenance.mod_merger.open')}
          </button>
        </div>
      }
    >
      <p className="text-[11px] text-base-content/60">
        {t('settings:maintenance.mod_merger.open_mods_hint')}
      </p>
      {gameId && open && <ModMergerModal open gameId={gameId} onClose={() => setOpen(false)} />}
    </SettingsSection>
  );
}
