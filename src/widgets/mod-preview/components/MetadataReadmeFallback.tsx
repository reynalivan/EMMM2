import { useEffect, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { ChevronDown, ChevronRight, FileText } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';

interface MetadataReadmeFallbackProps {
  gameId: string;
  activePath: string;
}

export function MetadataReadmeFallback({ gameId, activePath }: MetadataReadmeFallbackProps) {
  const { t } = useTranslation(['preview']);
  const [expanded, setExpanded] = useState(false);

  useEffect(() => {
    setExpanded(false);
  }, [gameId, activePath]);

  const readmeQuery = useQuery({
    queryKey: ['mod-readme-snippet', gameId, activePath],
    queryFn: async () => {
      if (typeof commands.readModReadmeSnippet !== 'function') {
        return null;
      }
      const text = await commands.readModReadmeSnippet(gameId, activePath);
      const trimmed = text?.trim() ?? '';
      return trimmed.length > 0 ? trimmed : null;
    },
    enabled: Boolean(gameId && activePath && typeof commands.readModReadmeSnippet === 'function'),
    staleTime: 60_000,
    retry: false,
  });

  if (!readmeQuery.data) {
    return null;
  }

  return (
    <div className="rounded border border-base-content/10 bg-base-100/40 px-2.5 py-1.5">
      <button
        type="button"
        className="flex w-full items-center justify-between gap-2 text-left text-xs font-medium text-base-content/75 hover:text-base-content"
        aria-expanded={expanded}
        onClick={() => setExpanded((prev) => !prev)}
      >
        <span className="flex items-center gap-1.5">
          <FileText size={12} aria-hidden="true" />
          <span>{t('preview:metadata.readme_label', 'README')}</span>
        </span>
        {expanded ? (
          <ChevronDown size={12} aria-hidden="true" />
        ) : (
          <ChevronRight size={12} aria-hidden="true" />
        )}
      </button>
      {expanded && (
        <pre className="mt-1.5 max-h-48 overflow-y-auto whitespace-pre-wrap break-words font-sans text-xs leading-relaxed text-base-content/75">
          {readmeQuery.data}
        </pre>
      )}
    </div>
  );
}
