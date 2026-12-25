import type { ReactNode } from 'react';
import { useMemo, useState } from 'react';
import { convertFileSrc } from '@tauri-apps/api/core';
import { ChevronDown, ChevronRight, Layers, Search, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { DiscoverCategoryDto } from '@/shared/api/tauri/bindings';
import type { ObjectSummary } from '@/entities/game-object';
import { useDiscoverSubcategories } from '../hooks/useDiscoverData';

interface DiscoverRailProps {
  categories: DiscoverCategoryDto[];
  selectedCategoryId: number | undefined;
  onSelectCategory: (id: number | undefined) => void;
  totalCount: number;
  objects: ObjectSummary[];
  safeModeActive: boolean;
  activeSearch: string;
  onSelectObject: (canonicalName: string) => void;
  loadingCategories?: boolean;
  loadingObjects?: boolean;
  className?: string;
  queueFooter?: ReactNode;
}

const CANONICAL_OBJECT_CATEGORIES = ['Character', 'Weapon', 'UI', 'Other'] as const;

function cleanCanonicalName(name: string): string {
  return name.replace(/\s*\(.*?\)\s*/g, '').trim();
}

interface CategoryBranchProps {
  cat: DiscoverCategoryDto;
  selectedCategoryId: number | undefined;
  onSelectCategory: (id: number | undefined) => void;
  depth?: number;
}

function CategoryBranch({
  cat,
  selectedCategoryId,
  onSelectCategory,
  depth = 0,
}: CategoryBranchProps) {
  const { t } = useTranslation('discover');
  const [expanded, setExpanded] = useState(false);
  const [iconFailed, setIconFailed] = useState(false);
  const hasChildren = (cat.subcategory_count ?? 0) > 0 && depth < 2;
  const { data: children = [], isLoading } = useDiscoverSubcategories(
    expanded && hasChildren ? cat.id : null,
  );
  const active = selectedCategoryId === cat.id;

  return (
    <div className="space-y-0.5">
      <div className="flex items-center gap-0.5">
        {hasChildren ? (
          <button
            type="button"
            onClick={() => setExpanded((v) => !v)}
            aria-label={expanded ? t('collapse_subcategories') : t('expand_subcategories')}
            aria-expanded={expanded}
            className="btn btn-ghost btn-xs btn-square h-6 w-5 shrink-0 text-base-content/55 hover:text-base-content"
          >
            {expanded ? (
              <ChevronDown className="h-3 w-3" aria-hidden="true" />
            ) : (
              <ChevronRight className="h-3 w-3" aria-hidden="true" />
            )}
          </button>
        ) : depth > 0 ? (
          <span className="w-4 shrink-0" aria-hidden="true" />
        ) : null}

        <button
          type="button"
          aria-current={active ? 'true' : undefined}
          title={`${cat.name} (${cat.mapped_category})`}
          onClick={() => {
            onSelectCategory(cat.id);
            if (hasChildren && !expanded) {
              setExpanded(true);
            }
          }}
          className={`flex min-w-0 flex-1 items-center justify-between gap-2 rounded-lg border px-2.5 py-1.5 text-left text-xs transition-[background-color,border-color,color,transform] duration-150 active:scale-[0.99] motion-reduce:transform-none motion-reduce:transition-none ${
            active
              ? 'border-primary/40 bg-primary/10 font-medium text-base-content'
              : 'border-transparent text-base-content/75 hover:bg-base-300/40 hover:text-base-content'
          }`}
        >
          <span className="flex min-w-0 items-center gap-1.5">
            {cat.icon_url && !iconFailed && (
              <img
                src={cat.icon_url}
                alt=""
                loading="lazy"
                decoding="async"
                width={16}
                height={16}
                onError={() => setIconFailed(true)}
                className="h-4 w-4 shrink-0 rounded-sm object-cover"
              />
            )}
            <span className="truncate">{cat.name}</span>
          </span>
          <span className="shrink-0 font-mono text-[11px] text-base-content/65 tabular-nums">
            {cat.item_count}
          </span>
        </button>
      </div>

      {expanded && hasChildren && (
        <div className="ml-3 max-h-56 space-y-0.5 overflow-y-auto border-l border-base-content/10 pl-1.5">
          {isLoading ? (
            <div className="px-2 py-1 text-[11px] text-base-content/55">
              {t('loading_subcategories')}
            </div>
          ) : (
            children.map((child) => (
              <CategoryBranch
                key={child.id}
                cat={child}
                selectedCategoryId={selectedCategoryId}
                onSelectCategory={onSelectCategory}
                depth={depth + 1}
              />
            ))
          )}
        </div>
      )}
    </div>
  );
}

export function DiscoverRail({
  categories,
  selectedCategoryId,
  onSelectCategory,
  totalCount,
  objects,
  safeModeActive,
  activeSearch,
  onSelectObject,
  loadingCategories = false,
  loadingObjects = false,
  className = '',
  queueFooter,
}: DiscoverRailProps) {
  const { t } = useTranslation('discover');
  const [failedThumbs, setFailedThumbs] = useState<Record<string, boolean>>({});
  const [categoriesOpen, setCategoriesOpen] = useState(true);
  const [objectsOpen, setObjectsOpen] = useState(true);
  const [objectFilter, setObjectFilter] = useState('');

  const selectedCategory = useMemo(
    () => categories.find((cat) => cat.id === selectedCategoryId),
    [categories, selectedCategoryId],
  );
  const mappedCategoryFilter = selectedCategory?.mapped_category;

  const groupedObjects = useMemo(() => {
    const query = objectFilter.trim().toLowerCase();
    const matching = mappedCategoryFilter
      ? objects.filter((obj) => (obj.object_type || 'Other') === mappedCategoryFilter)
      : objects;
    const baseObjects = matching.length > 0 ? matching : objects;
    const effectiveObjects = query
      ? baseObjects.filter((obj) => obj.name.toLowerCase().includes(query))
      : baseObjects;

    const groups = new Map<string, ObjectSummary[]>();
    for (const obj of effectiveObjects) {
      const cat = obj.object_type || 'Other';
      const list = groups.get(cat) ?? [];
      list.push(obj);
      groups.set(cat, list);
    }

    const orderedKeys = [
      ...CANONICAL_OBJECT_CATEGORIES.filter((c) => groups.has(c)),
      ...Array.from(groups.keys()).filter(
        (c) =>
          !CANONICAL_OBJECT_CATEGORIES.includes(c as (typeof CANONICAL_OBJECT_CATEGORIES)[number]),
      ),
    ];

    return orderedKeys.map((cat) => ({
      category: cat,
      items: groups.get(cat) ?? [],
    }));
  }, [objects, mappedCategoryFilter, objectFilter]);

  return (
    <aside
      aria-label={t('filters_rail_label')}
      className={`flex w-56 shrink-0 flex-col border-r border-base-content/10 bg-base-200/50 ${className}`}
    >
      <div className="space-y-1 border-b border-base-content/10 p-2.5">
        <button
          type="button"
          aria-expanded={categoriesOpen}
          onClick={() => setCategoriesOpen((v) => !v)}
          className="flex w-full items-center justify-between rounded-md px-2 py-1 text-left text-xs font-semibold text-base-content/75 transition-colors hover:bg-base-300/35 hover:text-base-content"
        >
          <span>{t('categories')}</span>
          {categoriesOpen ? (
            <ChevronDown className="h-3.5 w-3.5 text-base-content/60" aria-hidden="true" />
          ) : (
            <ChevronRight className="h-3.5 w-3.5 text-base-content/60" aria-hidden="true" />
          )}
        </button>

        {categoriesOpen && (
          <>
            <button
              type="button"
              aria-current={selectedCategoryId === undefined ? 'true' : undefined}
              onClick={() => onSelectCategory(undefined)}
              className={`flex w-full items-center justify-between rounded-lg border px-2.5 py-1.5 text-left text-xs font-medium transition-[background-color,border-color,color,transform] duration-150 active:scale-[0.99] motion-reduce:transform-none motion-reduce:transition-none ${
                selectedCategoryId === undefined
                  ? 'border-primary/40 bg-primary/10 text-base-content'
                  : 'border-transparent text-base-content/75 hover:bg-base-300/40 hover:text-base-content'
              }`}
            >
              <span className="flex items-center gap-2 truncate">
                <Layers className="h-3.5 w-3.5 shrink-0 text-primary" />
                <span className="truncate">{t('all_submissions')}</span>
              </span>
              {totalCount > 0 && selectedCategoryId === undefined && (
                <span className="font-mono text-[11px] text-primary tabular-nums">
                  {totalCount}
                </span>
              )}
            </button>

            {loadingCategories ? (
              <div className="space-y-1 pt-0.5">
                {Array.from({ length: 4 }).map((_, idx) => (
                  <div
                    key={idx}
                    className="h-7 animate-pulse rounded-lg bg-base-300/60 motion-reduce:animate-none"
                  />
                ))}
              </div>
            ) : categories.length === 0 ? (
              <p className="px-3 py-1.5 text-[11px] text-base-content/65">{t('no_categories')}</p>
            ) : (
              <div className="custom-scrollbar max-h-56 space-y-0.5 overflow-y-auto pr-0.5">
                {categories.map((cat) => (
                  <CategoryBranch
                    key={cat.id}
                    cat={cat}
                    selectedCategoryId={selectedCategoryId}
                    onSelectCategory={onSelectCategory}
                  />
                ))}
              </div>
            )}
          </>
        )}
      </div>

      <div className="px-2.5 pb-1 pt-2">
        <button
          type="button"
          aria-expanded={objectsOpen}
          onClick={() => setObjectsOpen((v) => !v)}
          className="flex w-full items-center justify-between gap-1 rounded-md px-2 py-1 text-left text-xs font-semibold text-base-content/75 transition-colors hover:bg-base-300/35 hover:text-base-content"
        >
          <span className="truncate">
            {t('filter_by_object')}
            {mappedCategoryFilter ? ` (${mappedCategoryFilter})` : ''}
          </span>
          {objectsOpen ? (
            <ChevronDown className="h-3.5 w-3.5 shrink-0 text-base-content/60" aria-hidden="true" />
          ) : (
            <ChevronRight
              className="h-3.5 w-3.5 shrink-0 text-base-content/60"
              aria-hidden="true"
            />
          )}
        </button>

        {objectsOpen && objects.length > 10 && (
          <div className="relative mt-1.5 px-0.5">
            <Search
              className="pointer-events-none absolute left-2.5 top-1/2 h-3 w-3 -translate-y-1/2 text-base-content/60"
              aria-hidden="true"
            />
            <input
              type="search"
              value={objectFilter}
              onChange={(e) => setObjectFilter(e.target.value)}
              placeholder={t('filter_objects_placeholder', 'Filter objects...')}
              aria-label={t('filter_objects_placeholder', 'Filter objects...')}
              className="input input-bordered input-xs w-full pl-7 pr-6 text-[11px]"
            />
            {objectFilter && (
              <button
                type="button"
                aria-label={t('clear')}
                onClick={() => setObjectFilter('')}
                className="btn btn-ghost btn-xs btn-square absolute right-1 top-1/2 h-5 min-h-5 w-5 -translate-y-1/2 text-base-content/65"
              >
                <X className="h-3 w-3" aria-hidden="true" />
              </button>
            )}
          </div>
        )}
      </div>

      {objectsOpen && (
        <div className="workspace-scroll-owner flex-1 space-y-2 overflow-y-auto px-2.5 pb-3">
          {loadingObjects ? (
            <div className="space-y-1.5 pt-1">
              {Array.from({ length: 5 }).map((_, idx) => (
                <div
                  key={idx}
                  className="h-9 animate-pulse rounded-lg bg-base-300/60 motion-reduce:animate-none"
                />
              ))}
            </div>
          ) : groupedObjects.length === 0 ? (
            <p className="px-2 py-3 text-[11px] text-base-content/65">{t('no_objects')}</p>
          ) : (
            groupedObjects.map((group) => (
              <div key={group.category} className="space-y-0.5">
                {!mappedCategoryFilter && groupedObjects.length > 1 && (
                  <div className="px-2 pt-1 text-[11px] font-semibold text-base-content/70">
                    {group.category}
                  </div>
                )}
                {group.items.map((obj) => {
                  const clean = cleanCanonicalName(obj.name);
                  const selected = activeSearch.toLowerCase() === clean.toLowerCase();
                  const count = safeModeActive ? obj.safe_mod_count : obj.mod_count;
                  const showThumb = Boolean(obj.thumbnail_path) && !failedThumbs[obj.id];

                  return (
                    <button
                      key={obj.id}
                      type="button"
                      aria-pressed={selected}
                      onClick={() => onSelectObject(clean)}
                      className={`flex w-full items-center gap-2.5 rounded-lg border px-2.5 py-1.5 text-left transition-[background-color,border-color,color,transform] duration-150 active:scale-[0.99] motion-reduce:transform-none motion-reduce:transition-none ${
                        selected
                          ? 'border-primary/40 bg-primary/10 text-base-content'
                          : 'border-transparent text-base-content/75 hover:bg-base-300/40 hover:text-base-content'
                      }`}
                    >
                      <div className="flex h-7 w-7 shrink-0 items-center justify-center overflow-hidden rounded-full border border-base-content/10 bg-base-100 text-[11px] font-semibold text-primary">
                        {showThumb && obj.thumbnail_path ? (
                          <img
                            src={convertFileSrc(obj.thumbnail_path)}
                            alt={obj.name}
                            loading="lazy"
                            onError={() => setFailedThumbs((prev) => ({ ...prev, [obj.id]: true }))}
                            className="h-full w-full object-cover object-top"
                          />
                        ) : (
                          clean.slice(0, 2).toUpperCase()
                        )}
                      </div>
                      <span className="min-w-0 flex-1 truncate text-xs font-medium">
                        {obj.name}
                      </span>
                      <span className="shrink-0 font-mono text-[11px] text-base-content/65 tabular-nums">
                        {count}
                      </span>
                    </button>
                  );
                })}
              </div>
            ))
          )}
        </div>
      )}

      {queueFooter}
    </aside>
  );
}
