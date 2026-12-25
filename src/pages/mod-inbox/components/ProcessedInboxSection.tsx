import { Archive } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { ProcessedModInboxDestination, ProcessedModInboxSource } from '../types';
import VirtualList from '@/shared/ui/components/ui/VirtualList';
import { EmptyState, ProcessedSourceRow } from '../ModInboxRows';

const getProcessedSourceKey = (source: ProcessedModInboxSource) => source.sourceId;

interface ProcessedInboxSectionProps {
  sources: ProcessedModInboxSource[];
  processedSelection: ReadonlySet<string>;
  usesVirtualList: boolean;
  initialOffset: () => number;
  onScrollOffsetChange: (offset: number) => void;
  onToggleSelection: (sourceId: string) => void;
  onOpenInApp: (destination: ProcessedModInboxDestination) => void;
  onOpenInExplorer: (destination: ProcessedModInboxDestination) => void;
}

export function ProcessedInboxSection({
  sources,
  processedSelection,
  usesVirtualList,
  initialOffset,
  onScrollOffsetChange,
  onToggleSelection,
  onOpenInApp,
  onOpenInExplorer,
}: ProcessedInboxSectionProps) {
  const { t } = useTranslation('mod_inbox');

  return (
    <section className="mx-auto flex min-h-0 w-full max-w-6xl flex-1 flex-col">
      {sources.length === 0 ? (
        <EmptyState
          icon={<Archive size={34} />}
          title={t('processed.empty_title')}
          description={t('processed.empty_description')}
        />
      ) : usesVirtualList ? (
        <VirtualList
          items={sources}
          getItemKey={getProcessedSourceKey}
          estimateSize={() => 190}
          ariaLabel={t('tabs.processed')}
          initialOffset={initialOffset}
          onScrollOffsetChange={onScrollOffsetChange}
          className="pr-1 scrollbar-thin scrollbar-track-transparent scrollbar-thumb-base-content/20"
          renderItem={(source) => (
            <div className="pb-3">
              <ProcessedSourceRow
                source={source}
                selected={processedSelection.has(source.sourceId)}
                onToggle={() => onToggleSelection(source.sourceId)}
                onOpenInApp={onOpenInApp}
                onOpenInExplorer={onOpenInExplorer}
              />
            </div>
          )}
        />
      ) : (
        <div className="space-y-3">
          {sources.map((source) => (
            <ProcessedSourceRow
              key={source.sourceId}
              source={source}
              selected={processedSelection.has(source.sourceId)}
              onToggle={() => onToggleSelection(source.sourceId)}
              onOpenInApp={onOpenInApp}
              onOpenInExplorer={onOpenInExplorer}
            />
          ))}
        </div>
      )}
    </section>
  );
}
