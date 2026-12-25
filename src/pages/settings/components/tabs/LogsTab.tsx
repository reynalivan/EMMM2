import { ExternalLink, Terminal } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { commands } from '../../../../shared/api/tauri/bindings';
import { formatAppError } from '../../../../shared/lib/appError';
import { OPEN_LOG_DRAWER_EVENT } from '@/shared/lib/logLevel';
import { useToastStore } from '@/shared/ui/toast';
import { SettingsSection } from '../SettingsLayout';

export default function LogsTab() {
  const { t } = useTranslation(['settings', 'common']);
  const addToast = useToastStore((state) => state.addToast);

  const openLogFolder = async () => {
    try {
      await commands.openLogFolder();
    } catch (error) {
      console.error(error);
      addToast('error', t('settings:logs.folder_failed', { error: formatAppError(error) }));
    }
  };

  const openLiveViewer = () => {
    window.dispatchEvent(new CustomEvent(OPEN_LOG_DRAWER_EVENT));
  };

  return (
    <SettingsSection
      id="logs-heading"
      title={t('settings:logs.title')}
      description={t('settings:logs.desc')}
      action={
        <div className="flex items-center gap-2">
          <button type="button" className="btn btn-sm btn-primary gap-2" onClick={openLiveViewer}>
            <Terminal size={14} aria-hidden="true" />
            {t('settings:logs.open_viewer')}
          </button>

          <button
            type="button"
            className="btn btn-sm btn-outline gap-2"
            onClick={() => void openLogFolder()}
          >
            <ExternalLink size={14} aria-hidden="true" />
            {t('settings:logs.open_folder')}
          </button>
        </div>
      }
    >
      <div className="mt-2 rounded-lg border border-base-300 bg-base-200/25 p-4 text-sm text-base-content/75">
        <p>{t('settings:logs.unified_hint')}</p>
      </div>
    </SettingsSection>
  );
}
