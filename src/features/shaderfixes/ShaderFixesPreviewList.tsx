import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';

export interface ShaderFixCandidateItem {
  rel_path: string;
  size_bytes: number;
  conflicts_existing: boolean;
  identical_existing: boolean;
}

interface ShaderFixesPreviewListProps {
  items: readonly ShaderFixCandidateItem[];
  onInstall?: (allowOverwrite: boolean) => void;
  onUninstall?: () => void;
  busy?: boolean;
}

export function ShaderFixesPreviewList({
  items,
  onInstall,
  onUninstall,
  busy,
}: ShaderFixesPreviewListProps) {
  const { t } = useTranslation('common');
  const [allowOverwrite, setAllowOverwrite] = useState(false);

  useEffect(() => {
    setAllowOverwrite(false);
  }, [items]);

  if (items.length === 0) return null;

  const hasConflicts = items.some((item) => item.conflicts_existing);
  const hasInstalled = items.some((item) => item.identical_existing);

  return (
    <section className="rounded-lg border border-base-content/10 bg-base-200/40 p-3 text-xs">
      <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
        <h3 className="font-semibold">{t('shaderfixes.title')}</h3>
        <div className="flex flex-wrap items-center gap-1.5">
          {onUninstall && hasInstalled && (
            <button
              type="button"
              className="btn btn-ghost btn-xs text-error"
              disabled={busy}
              onClick={onUninstall}
            >
              {t('shaderfixes.uninstall', 'Uninstall')}
            </button>
          )}
          {onInstall && (
            <button
              type="button"
              className="btn btn-primary btn-xs"
              disabled={busy}
              onClick={() => onInstall(allowOverwrite)}
            >
              {t('shaderfixes.install')}
            </button>
          )}
        </div>
      </div>
      {hasConflicts && onInstall && (
        <label className="mb-2 flex cursor-pointer items-center gap-1.5 text-[11px] text-warning">
          <input
            type="checkbox"
            className="checkbox checkbox-xs checkbox-warning"
            checked={allowOverwrite}
            onChange={(e) => setAllowOverwrite(e.target.checked)}
          />
          {t('shaderfixes.allow_overwrite')}
        </label>
      )}
      <ul className="flex flex-col gap-1">
        {items.map((item) => (
          <li key={item.rel_path} className="flex items-center justify-between gap-2">
            <span className="truncate font-mono">{item.rel_path}</span>
            {item.conflicts_existing ? (
              <span className="badge badge-warning badge-xs">{t('shaderfixes.conflict')}</span>
            ) : item.identical_existing ? (
              <span className="badge badge-ghost badge-xs">{t('shaderfixes.identical')}</span>
            ) : null}
          </li>
        ))}
      </ul>
    </section>
  );
}
