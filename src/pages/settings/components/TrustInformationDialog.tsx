import { ExternalLink, X } from 'lucide-react';
import { useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { useDialogSync } from '@/shared/lib/hooks/useDialogSync';

export type TrustDocument = 'privacy' | 'terms' | 'credits';

interface CreditEntry {
  name: string;
  repo: string;
  license: string;
  url?: string;
  note: string;
}

const CREDIT_ENTRIES: CreditEntry[] = [
  {
    name: 'tree-sitter-migoto',
    repo: 'lupomikti/tree-sitter-migoto',
    license: 'MIT',
    url: 'https://github.com/lupomikti/tree-sitter-migoto',
    note: 'Direct Rust crate dependency (0.9.4) for 3DMigoto INI AST diagnostics and syntax highlighting.',
  },
  {
    name: 'LeoTools',
    repo: 'leotorrez/LeoTools',
    license: 'MPL-2.0',
    url: 'https://github.com/leotorrez/LeoTools',
    note: 'Curated runtime helper downloads (ORFix, Region, Offset, TextureDebugger), legacy hash-swap tables, and Animation.ini speed-controller pattern.',
  },
  {
    name: 'GI-Model-Importer',
    repo: 'SilentNightSound/GI-Model-Importer',
    license: 'GPL-3.0',
    url: 'https://github.com/SilentNightSound/GI-Model-Importer',
    note: 'Reference tables for Global ↔ CN character hash and vertex-group remapping.',
  },
  {
    name: 'AnimeStudio',
    repo: 'Escartem/AnimeStudio',
    license: 'MIT',
    url: 'https://github.com/Escartem/AnimeStudio',
    note: 'Solo-alpha grayscale RGBA preview, 3D viewer diagnostic modes, read-only DDS header inspection, and blob-SHA caching pattern.',
  },
  {
    name: 'XXMI-Menu-Maker',
    repo: 'XingNian-www/XXMI-Menu-Maker',
    license: 'MIT',
    url: 'https://github.com/XingNian-www/XXMI-Menu-Maker',
    note: '3DMigoto INI section taxonomy and menu heuristics reference.',
  },
  {
    name: 'QuickImportXXMI',
    repo: 'Seris0/QuickImportXXMI',
    license: 'MIT',
    url: 'https://github.com/Seris0/QuickImportXXMI',
    note: 'Character/skin alias normalization, diffuse texture fallback ordering, and trianglestrip decoding reference.',
  },
  {
    name: '3dmigoto-merger',
    repo: 'Satan-23333/3dmigoto-merger',
    license: 'GPL-3.0',
    url: 'https://github.com/Satan-23333/3dmigoto-merger',
    note: 'Workflow reference for repairing external merged.ini asset paths.',
  },
  {
    name: 'Blender-StellarToon',
    repo: 'festivities/Blender-StellarToon',
    license: 'GPL-3.0',
    url: 'https://github.com/festivities/Blender-StellarToon',
    note: 'Conceptual reference for LightMap channel unpacking and stepped cel shading response.',
  },
  {
    name: 'blender-3dmigoto-importer',
    repo: 'Lonelyplanet2005/blender-3dmigoto-importer',
    license: 'MIT',
    url: 'https://github.com/Lonelyplanet2005/blender-3dmigoto-importer',
    note: 'Reference for DDS DX10 header probing, format-token filtering, and UV area-correlation decoding.',
  },
];

interface TrustInformationDialogProps {
  document: TrustDocument | null;
  onClose: () => void;
}

const SECTION_KEYS = ['one', 'two', 'three', 'four', 'five', 'six'] as const;

const DOCUMENT_URLS = {
  privacy: 'https://github.com/reynalivan/EMMM2/blob/main/PRIVACY.md',
  terms: 'https://github.com/reynalivan/EMMM2/blob/main/TERMS.md',
  credits: 'https://github.com/reynalivan/EMMM2/blob/main/THIRD_PARTY_NOTICES.md',
} as const;

export function TrustInformationDialog({ document, onClose }: TrustInformationDialogProps) {
  const { t } = useTranslation('settings');
  const dialogRef = useRef<HTMLDialogElement>(null);
  const [linkError, setLinkError] = useState<string | null>(null);
  useDialogSync(dialogRef, document !== null);

  const closeDialog = () => {
    setLinkError(null);
    dialogRef.current?.close();
    onClose();
  };

  const handleOpenExternal = (url: string) => {
    setLinkError(null);
    void commands.browserOpenExternally(url).catch((cause) => {
      setLinkError(t('general.trust.credits.open_failed', { error: formatAppError(cause) }));
    });
  };

  if (!document) return null;

  const isPrivacy = document === 'privacy';
  const isCredits = document === 'credits';
  const docPrefix = isPrivacy ? 'general.trust.privacy' : 'general.trust.terms';
  const title = isCredits ? t('general.trust.credits.title') : t(`${docPrefix}.title`);
  const documentUrl = DOCUMENT_URLS[document];

  return (
    <dialog
      ref={dialogRef}
      className="modal bg-overlay-mask"
      aria-modal="true"
      aria-labelledby="trust-information-title"
      onCancel={(event) => {
        event.preventDefault();
        closeDialog();
      }}
    >
      <section className="modal-box flex max-h-[82vh] max-w-2xl flex-col overflow-hidden border border-base-content/10 bg-base-100 p-0 shadow-none">
        <header className="flex shrink-0 items-center justify-between border-b border-base-300 px-6 py-4">
          <div>
            <h3 id="trust-information-title" className="text-base font-semibold">
              {title}
            </h3>
            <p className="text-xs text-base-content/55">
              {isCredits
                ? t('general.trust.credits.subtitle')
                : t('general.trust.last_updated', 'Last updated: December 2026')}
            </p>
          </div>
          <button
            type="button"
            className="btn btn-ghost btn-sm btn-square"
            aria-label={t('general.trust.close_dialog')}
            onClick={closeDialog}
          >
            <X size={18} />
          </button>
        </header>
        <div className="min-h-0 overflow-y-auto px-6 py-5 text-sm leading-6 text-base-content/75">
          {isCredits ? (
            <div className="space-y-4">
              {linkError && (
                <div
                  className="rounded-md border border-error/25 bg-error/10 p-2.5 text-xs text-error"
                  role="alert"
                >
                  {linkError}
                </div>
              )}
              <ul className="divide-y divide-base-300/70">
                {CREDIT_ENTRIES.map((entry) => (
                  <li key={entry.repo} className="py-3 first:pt-0 last:pb-0">
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="font-semibold text-base-content">{entry.name}</span>
                        <span className="badge badge-outline badge-xs font-mono">
                          {entry.license}
                        </span>
                      </div>
                      {entry.url ? (
                        <button
                          type="button"
                          className="btn btn-ghost btn-xs gap-1 text-primary"
                          onClick={() => handleOpenExternal(entry.url!)}
                        >
                          <span className="font-mono text-[11px]">{entry.repo}</span>
                          <ExternalLink size={12} aria-hidden="true" />
                        </button>
                      ) : (
                        <span className="font-mono text-[11px] text-base-content/55">
                          {entry.repo}
                        </span>
                      )}
                    </div>
                    <p className="mt-1 text-xs leading-5 text-base-content/70">{entry.note}</p>
                  </li>
                ))}
              </ul>
              <p className="border-t border-base-300/70 pt-3 text-xs text-base-content/60">
                {t('general.trust.credits.footer')}
              </p>
            </div>
          ) : (
            <div className="space-y-5">
              {linkError && (
                <div
                  className="rounded-md border border-error/25 bg-error/10 p-2.5 text-xs text-error"
                  role="alert"
                >
                  {linkError}
                </div>
              )}
              {SECTION_KEYS.map((key) => (
                <section key={key}>
                  <h4 className="font-semibold text-base-content">
                    {t(`${docPrefix}.section_${key}`)}
                  </h4>
                  <p className="mt-1.5">{t(`${docPrefix}.body_${key}`)}</p>
                </section>
              ))}
              <div className="flex justify-end border-t border-base-300/70 pt-3">
                <button
                  type="button"
                  className="btn btn-ghost btn-xs gap-1.5 text-primary"
                  onClick={() => handleOpenExternal(documentUrl)}
                >
                  <span>{t('general.trust.view_online')}</span>
                  <ExternalLink size={12} aria-hidden="true" />
                </button>
              </div>
            </div>
          )}
        </div>
      </section>
      <form method="dialog" className="modal-backdrop">
        <button type="button" onClick={closeDialog}>
          {t('general.trust.close')}
        </button>
      </form>
    </dialog>
  );
}
