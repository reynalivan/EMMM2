import type { ReactNode } from 'react';
import { ChevronDown, ChevronRight, type Sparkles } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { StudioTab } from './studioConstants';

export interface AccordionSectionItem {
  id: StudioTab;
  labelKey: string;
  summary?: string | null;
  hasDot?: boolean;
  accentClass: string;
  Icon: typeof Sparkles;
  renderContent: () => ReactNode;
}

interface StudioAccordionProps {
  activeTab: StudioTab;
  hasZzmiSlotfix: boolean;
  sections: AccordionSectionItem[];
  onSelectTab: (tab: StudioTab) => void;
}

export function StudioAccordion({
  activeTab,
  hasZzmiSlotfix,
  sections,
  onSelectTab,
}: StudioAccordionProps) {
  const { t } = useTranslation('common');

  return (
    <div className="min-h-0 flex-1 overflow-y-auto bg-base-100 [scrollbar-gutter:stable]">
      {hasZzmiSlotfix && (
        <div className="mx-3 mt-3 rounded-xl border border-info/25 bg-info/10 px-3 py-1.5 text-[11px] text-info">
          {t('glossy_skin.zzmi_slotfix_notice')}
        </div>
      )}
      <div className="divide-y divide-base-content/10">
        {sections.map((section) => {
          const isOpen = activeTab === section.id;
          const Icon = section.Icon;
          return (
            <section key={section.id} className="bg-base-100">
              <button
                type="button"
                aria-expanded={isOpen}
                className={`flex w-full items-center justify-between gap-2 px-4 py-3 text-left text-xs font-semibold transition-colors ${
                  isOpen
                    ? 'bg-base-200/45 text-base-content'
                    : 'text-base-content/75 hover:bg-base-200/30 hover:text-base-content'
                }`}
                onClick={() => onSelectTab(section.id)}
              >
                <span className="inline-flex min-w-0 items-center gap-2">
                  <Icon
                    size={14}
                    className={`shrink-0 ${isOpen ? section.accentClass : 'opacity-65'}`}
                    aria-hidden="true"
                  />
                  <span className="truncate">{t(section.labelKey)}</span>
                  {section.hasDot && (
                    <span
                      aria-hidden="true"
                      className={`h-1.5 w-1.5 shrink-0 rounded-full bg-current ${section.accentClass}`}
                    />
                  )}
                </span>
                <span className="inline-flex shrink-0 items-center gap-1.5">
                  {section.summary && !isOpen && (
                    <span className="max-w-28 truncate rounded-md bg-base-200/75 px-1.5 py-0.5 text-[10px] font-medium opacity-75">
                      {section.summary}
                    </span>
                  )}
                  {isOpen ? (
                    <ChevronDown size={14} className="opacity-65" aria-hidden="true" />
                  ) : (
                    <ChevronRight size={14} className="opacity-45" aria-hidden="true" />
                  )}
                </span>
              </button>
              {isOpen && (
                <div className="border-t border-base-content/5 px-4 py-3.5">
                  {section.renderContent()}
                </div>
              )}
            </section>
          );
        })}
      </div>
    </div>
  );
}
