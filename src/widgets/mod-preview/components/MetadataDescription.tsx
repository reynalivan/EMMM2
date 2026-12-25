import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';

interface MetadataDescriptionProps {
  modId: string | null;
  activePath: string | null;
  descriptionDraft: string;
}

export function MetadataDescription({
  modId,
  activePath,
  descriptionDraft,
}: MetadataDescriptionProps) {
  const { t } = useTranslation(['preview']);
  const [expanded, setExpanded] = useState(false);

  useEffect(() => {
    setExpanded(false);
  }, [modId, activePath]);

  if (!descriptionDraft) {
    return null;
  }

  const isLong = descriptionDraft.length > 180 || descriptionDraft.split('\n').length > 3;

  return (
    <div className="space-y-1">
      <p
        className={`whitespace-pre-wrap text-sm leading-relaxed text-base-content/80 ${
          !expanded && isLong ? 'line-clamp-3' : ''
        }`}
      >
        {descriptionDraft}
      </p>
      {isLong && (
        <button
          type="button"
          className="btn btn-ghost btn-xs -ml-2 text-base-content/60 hover:text-base-content"
          onClick={() => setExpanded((prev) => !prev)}
        >
          {expanded
            ? t('preview:actions.show_less', 'Show less')
            : t('preview:actions.show_more', 'Show more')}
        </button>
      )}
    </div>
  );
}
