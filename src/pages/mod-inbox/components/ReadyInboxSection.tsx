import { PackageOpen } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { ModInboxEntry } from '../types';
import VirtualList from '@/shared/ui/components/ui/VirtualList';
import { EmptyState, ReadyEntryRow } from '../ModInboxRows';

const getReadyEntryKey = (entry: ModInboxEntry) => entry.entryKey;

interface ReadyInboxSectionProps {
  entries: ModInboxEntry[];
  readySelection: ReadonlySet<string>;
  usesVirtualList: boolean;
  initialOffset: () => number;
  onScrollOffsetChange: (offset: number) => void;
  onToggleSelection: (key: string) => void;
  onResumeBatch: (batchId: string) => void;
}

export function ReadyInboxSection({
  entries,
  readySelection,
  usesVirtualList,
  initialOffset,
  onScrollOffsetChange,
  onToggleSelection,
  onResumeBatch,
}: ReadyInboxSectionProps) {
  const { t } = useTranslation('mod_inbox');

  return (
    <section className="mx-auto flex min-h-0 w-full max-w-6xl flex-1 flex-col">
      {entries.length === 0 ? (
        <EmptyState
          icon={<PackageOpen size={34} />}
          title={t('ready.empty_title')}
          description={t('ready.empty_description')}
        />
      ) : usesVirtualList ? (
        <VirtualList
          items={entries}
          getItemKey={getReadyEntryKey}
          estimateSize={() => 104}
          ariaLabel={t('tabs.ready')}
          initialOffset={initialOffset}
          onScrollOffsetChange={onScrollOffsetChange}
          className="pr-1 scrollbar-thin scrollbar-track-transparent scrollbar-thumb-base-content/20"
          renderItem={(entry) => (
            <div className="pb-3">
              <ReadyEntryRow
                entry={entry}
                selected={readySelection.has(entry.entryKey)}
                onToggle={() => onToggleSelection(entry.entryKey)}
                onResume={() => {
                  if (entry.pendingBatchId) onResumeBatch(entry.pendingBatchId);
                }}
              />
            </div>
          )}
        />
      ) : (
        <div className="space-y-3">
          {entries.map((entry) => (
            <ReadyEntryRow
              key={entry.entryKey}
              entry={entry}
              selected={readySelection.has(entry.entryKey)}
              onToggle={() => onToggleSelection(entry.entryKey)}
              onResume={() => {
                if (entry.pendingBatchId) onResumeBatch(entry.pendingBatchId);
              }}
            />
          ))}
        </div>
      )}
    </section>
  );
}
