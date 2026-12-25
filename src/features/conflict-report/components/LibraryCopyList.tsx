import { useTranslation } from 'react-i18next';
import type { LibraryCopyInfoDto } from '@/shared/api/tauri/bindings';

interface LibraryCopyListProps {
  copies: LibraryCopyInfoDto[];
  fallbackModsPaths?: string[];
  shadowedInMods: boolean;
  busyKeys: ReadonlySet<string>;
  fullPath?: boolean;
  onDisableCopy: (relativePath: string) => void;
}

export function LibraryCopyList({
  copies,
  fallbackModsPaths = [],
  shadowedInMods,
  busyKeys,
  fullPath = false,
  onDisableCopy,
}: LibraryCopyListProps) {
  const { t } = useTranslation(['settings']);
  const rows: LibraryCopyInfoDto[] =
    copies.length > 0
      ? copies
      : fallbackModsPaths.map((relative_path) => ({
          location: 'mods',
          relative_path,
          version: null,
          recommended: false,
        }));
  const modsCount = rows.filter((row) => row.location === 'mods').length;

  return (
    <div className="divide-y divide-base-content/10 overflow-hidden rounded-lg border border-base-content/10 bg-base-100/60">
      {rows.map((copy) => {
        const canDisable =
          copy.location === 'mods' && (shadowedInMods || modsCount > 1 || copies.length === 0);
        const displayPath =
          copy.location === 'core' && !copy.relative_path.startsWith('Core/')
            ? `Core/${copy.relative_path}`
            : copy.relative_path;
        return (
          <div
            key={`${copy.location}:${copy.relative_path}`}
            className="flex flex-wrap items-start justify-between gap-2 px-3 py-2"
          >
            <div className="min-w-0 flex-1 space-y-1">
              <div className="flex flex-wrap items-center gap-1.5 text-[11px]">
                <span className="font-medium text-base-content/80">
                  {t(`settings:maintenance.runtime_libraries.sources.${copy.location}`)}
                </span>
                {copy.version && (
                  <span className="font-mono text-base-content/55">v{copy.version}</span>
                )}
                {copy.recommended && (
                  <span className="badge badge-success badge-soft badge-xs">
                    {t('settings:maintenance.runtime_libraries.recommended')}
                  </span>
                )}
              </div>
              <span
                className={`block font-mono text-[11px] leading-relaxed text-base-content/75 ${
                  fullPath ? 'break-all select-all' : 'truncate'
                }`}
                title={displayPath}
              >
                {displayPath}
              </span>
            </div>
            {canDisable && (
              <button
                type="button"
                className="btn btn-outline btn-xs shrink-0"
                disabled={busyKeys.has(copy.relative_path)}
                onClick={() => onDisableCopy(copy.relative_path)}
              >
                {t('settings:maintenance.runtime_libraries.disable_copy')}
              </button>
            )}
          </div>
        );
      })}
    </div>
  );
}
