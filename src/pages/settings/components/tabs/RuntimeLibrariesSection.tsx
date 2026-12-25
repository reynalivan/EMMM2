import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { RuntimeLibrariesInspectButton, RuntimeLibrariesPanel } from '@/features/conflict-report';
import { SettingsSection } from '../SettingsLayout';

interface RuntimeLibrariesSectionProps {
  gameId: string | null;
}

export function RuntimeLibrariesSection({ gameId }: RuntimeLibrariesSectionProps) {
  const { t } = useTranslation(['settings']);
  const queryClient = useQueryClient();
  const [refreshing, setRefreshing] = useState(false);

  const handleInspect = async () => {
    if (!gameId) return;
    setRefreshing(true);
    try {
      await queryClient.refetchQueries({ queryKey: ['runtimeLibraryStatus', gameId] });
    } finally {
      setRefreshing(false);
    }
  };

  return (
    <SettingsSection
      id="runtime-libraries-heading"
      title={t('settings:maintenance.runtime_libraries.title')}
      description={t('settings:maintenance.runtime_libraries.desc')}
      action={
        <RuntimeLibrariesInspectButton
          gameId={gameId}
          isFetching={refreshing}
          onInspect={() => void handleInspect()}
        />
      }
    >
      <RuntimeLibrariesPanel gameId={gameId} />
    </SettingsSection>
  );
}
