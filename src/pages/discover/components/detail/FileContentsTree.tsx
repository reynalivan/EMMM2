import { useMemo, useState } from 'react';
import {
  AlertTriangle,
  Box,
  ChevronRight,
  File,
  FileCode2,
  FileText,
  Folder,
  FolderOpen,
  FolderTree,
  Image as ImageIcon,
  Loader2,
  Search,
  X,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { getExtension } from '@/shared/lib/dropClassification';
import { useDiscoverFileContents } from '../../hooks/useDiscoverData';

interface TreeFolderNode {
  kind: 'folder';
  name: string;
  path: string;
  children: TreeNode[];
  fileCount: number;
}

interface TreeFileNode {
  kind: 'file';
  name: string;
  path: string;
  ext: string;
}

type TreeNode = TreeFolderNode | TreeFileNode;

const EXEC_EXTS = new Set(['exe', 'dll', 'bat', 'cmd', 'ps1', 'msi']);
const CODE_EXTS = new Set(['ini', 'hlsl', 'fx', 'py', 'lua', 'shader']);
const IMAGE_EXTS = new Set(['dds', 'png', 'jpg', 'jpeg', 'webp', 'tga', 'bmp']);
const MESH_EXTS = new Set(['ib', 'buf', 'vb', 'obj', 'fbx', 'blend', 'pak', 'sig', 'ucas', 'utoc']);
const TEXT_EXTS = new Set(['txt', 'md', 'json', 'toml', 'yaml', 'yml', 'csv', 'log']);

function getFileVisual(ext: string) {
  if (EXEC_EXTS.has(ext)) {
    return { Icon: AlertTriangle, iconClass: 'text-error', extClass: 'text-error font-semibold' };
  }
  if (CODE_EXTS.has(ext)) {
    return { Icon: FileCode2, iconClass: 'text-info', extClass: 'text-info/80' };
  }
  if (IMAGE_EXTS.has(ext)) {
    return { Icon: ImageIcon, iconClass: 'text-success', extClass: 'text-success/80' };
  }
  if (MESH_EXTS.has(ext)) {
    return { Icon: Box, iconClass: 'text-warning', extClass: 'text-warning/80' };
  }
  if (TEXT_EXTS.has(ext)) {
    return {
      Icon: FileText,
      iconClass: 'text-base-content/70',
      extClass: 'text-base-content/65',
    };
  }
  return { Icon: File, iconClass: 'text-base-content/65', extClass: 'text-base-content/65' };
}

function buildFileTree(entries: string[]): TreeNode[] {
  interface MutableFolder {
    name: string;
    path: string;
    folders: Map<string, MutableFolder>;
    files: TreeFileNode[];
  }

  const root: MutableFolder = { name: '', path: '', folders: new Map(), files: [] };

  for (const rawEntry of entries) {
    const segments = rawEntry.split(/[\\/]+/).filter(Boolean);
    if (segments.length === 0) continue;

    let current = root;
    for (let i = 0; i < segments.length - 1; i += 1) {
      const seg = segments[i];
      const nextPath = current.path ? `${current.path}/${seg}` : seg;
      let folder = current.folders.get(seg);
      if (!folder) {
        folder = { name: seg, path: nextPath, folders: new Map(), files: [] };
        current.folders.set(seg, folder);
      }
      current = folder;
    }

    const fileName = segments[segments.length - 1];
    current.files.push({
      kind: 'file',
      name: fileName,
      path: rawEntry,
      ext: getExtension(fileName),
    });
  }

  const finalize = (folder: MutableFolder): TreeNode[] => {
    const folderNodes: TreeFolderNode[] = Array.from(folder.folders.values())
      .sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }))
      .map((child) => {
        const children = finalize(child);
        const fileCount = children.reduce(
          (sum, node) => sum + (node.kind === 'folder' ? node.fileCount : 1),
          0,
        );
        return {
          kind: 'folder',
          name: child.name,
          path: child.path,
          children,
          fileCount,
        };
      });

    const fileNodes = folder.files.sort((a, b) =>
      a.name.localeCompare(b.name, undefined, { numeric: true }),
    );

    return [...folderNodes, ...fileNodes];
  };

  return finalize(root);
}

function summarizeExtensions(entries: string[]): Array<{ ext: string; count: number }> {
  const counts = new Map<string, number>();
  for (const entry of entries) {
    const ext = getExtension(entry.split(/[\\/]+/).pop() ?? entry);
    if (!ext) continue;
    counts.set(ext, (counts.get(ext) ?? 0) + 1);
  }
  return Array.from(counts.entries())
    .sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
    .slice(0, 4)
    .map(([ext, count]) => ({ ext, count }));
}

function TreeBranch({
  nodes,
  depth,
  totalCount,
  searchActive,
  expandedOverrides,
  onToggleFolder,
}: {
  nodes: TreeNode[];
  depth: number;
  totalCount: number;
  searchActive: boolean;
  expandedOverrides: Record<string, boolean>;
  onToggleFolder: (path: string, currentlyOpen: boolean) => void;
}) {
  return (
    <ul className={`space-y-0.5 ${depth > 0 ? 'ml-2.5 border-l border-base-content/10 pl-2' : ''}`}>
      {nodes.map((node) => {
        if (node.kind === 'folder') {
          const defaultOpen = searchActive || depth === 0 || totalCount <= 30;
          const isOpen = expandedOverrides[node.path] ?? defaultOpen;
          const FolderIcon = isOpen ? FolderOpen : Folder;

          return (
            <li key={`d:${node.path}`}>
              <button
                type="button"
                aria-expanded={isOpen}
                onClick={() => onToggleFolder(node.path, isOpen)}
                className="flex w-full items-center gap-1.5 rounded-md px-1.5 py-1 text-left text-[11px] font-medium text-base-content/90 transition-colors hover:bg-base-content/5"
              >
                <ChevronRight
                  className={`h-3 w-3 shrink-0 text-base-content/65 transition-transform duration-150 ${
                    isOpen ? 'rotate-90' : ''
                  }`}
                  aria-hidden="true"
                />
                <FolderIcon className="h-3.5 w-3.5 shrink-0 text-primary/80" aria-hidden="true" />
                <span className="min-w-0 flex-1 truncate font-mono" title={node.path}>
                  {node.name}
                </span>
                <span className="shrink-0 font-mono text-[11px] text-base-content/65 tabular-nums">
                  {node.fileCount}
                </span>
              </button>
              {isOpen && (
                <TreeBranch
                  nodes={node.children}
                  depth={depth + 1}
                  totalCount={totalCount}
                  searchActive={searchActive}
                  expandedOverrides={expandedOverrides}
                  onToggleFolder={onToggleFolder}
                />
              )}
            </li>
          );
        }

        const { Icon, iconClass, extClass } = getFileVisual(node.ext);
        return (
          <li
            key={`f:${node.path}`}
            title={node.path}
            className="flex items-center gap-1.5 rounded-md px-1.5 py-1 text-[11px] transition-colors hover:bg-base-content/5"
          >
            <span className="w-3 shrink-0" aria-hidden="true" />
            <Icon className={`h-3.5 w-3.5 shrink-0 ${iconClass}`} aria-hidden="true" />
            <span className="min-w-0 flex-1 truncate font-mono text-base-content/80">
              {node.name}
            </span>
            {node.ext && (
              <span className={`shrink-0 font-mono text-[11px] uppercase ${extClass}`}>
                {node.ext}
              </span>
            )}
          </li>
        );
      })}
    </ul>
  );
}

export function FileContentsTree({ fileId }: { fileId: number }) {
  const { t } = useTranslation('discover');
  const [open, setOpen] = useState(false);
  const [filterText, setFilterText] = useState('');
  const [expandedOverrides, setExpandedOverrides] = useState<Record<string, boolean>>({});
  const { data: entries = [], isLoading } = useDiscoverFileContents(fileId, open);

  const normalizedQuery = filterText.trim().toLowerCase();
  const filteredEntries = useMemo(() => {
    if (!normalizedQuery) return entries;
    return entries.filter((entry) => entry.toLowerCase().includes(normalizedQuery));
  }, [entries, normalizedQuery]);

  const treeNodes = useMemo(() => buildFileTree(filteredEntries), [filteredEntries]);
  const extSummary = useMemo(() => summarizeExtensions(entries), [entries]);
  const showFilter = entries.length >= 12;

  const handleToggleFolder = (path: string, currentlyOpen: boolean) => {
    setExpandedOverrides((prev) => ({ ...prev, [path]: !currentlyOpen }));
  };

  return (
    <div className="border-t border-base-content/10 pt-2">
      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        aria-expanded={open}
        className="flex w-full items-center justify-between gap-2 rounded-md px-2 py-1.5 text-left text-[11px] transition-colors hover:bg-base-200/70"
      >
        <span className="inline-flex min-w-0 items-center gap-1.5 font-medium text-base-content/80">
          <ChevronRight
            className={`h-3.5 w-3.5 shrink-0 text-base-content/50 transition-transform duration-150 ${
              open ? 'rotate-90' : ''
            }`}
            aria-hidden="true"
          />
          <FolderTree className="h-3.5 w-3.5 shrink-0 text-primary" aria-hidden="true" />
          <span className="truncate tabular-nums">
            {entries.length > 0
              ? t('detail.preview_contents', { count: entries.length })
              : t('detail.preview_contents_label', 'Files')}
          </span>
        </span>

        {open && extSummary.length > 0 && (
          <span className="hidden shrink-0 items-center gap-1.5 sm:inline-flex">
            {extSummary.map(({ ext, count }) => (
              <span
                key={ext}
                className="rounded border border-base-content/10 bg-base-200/80 px-1.5 py-0.5 font-mono text-[11px] leading-none text-base-content/70 tabular-nums"
              >
                .{ext} <span className="text-base-content/65">{count}</span>
              </span>
            ))}
          </span>
        )}
      </button>

      {open && (
        <div className="mt-1.5 overflow-hidden rounded-lg border border-base-content/10 bg-base-200/50">
          {showFilter && !isLoading && entries.length > 0 && (
            <div className="flex items-center gap-2 border-b border-base-content/10 bg-base-200/70 px-2.5 py-1.5">
              <Search className="h-3 w-3 shrink-0 text-base-content/65" aria-hidden="true" />
              <input
                type="text"
                aria-label={t('detail.filter_contents_placeholder', 'Filter files...')}
                value={filterText}
                onChange={(e) => setFilterText(e.target.value)}
                placeholder={t('detail.filter_contents_placeholder', 'Filter files...')}
                className="min-w-0 flex-1 bg-transparent font-mono text-[11px] text-base-content placeholder:text-base-content/65 focus:outline-none"
              />
              {normalizedQuery && (
                <>
                  <span className="shrink-0 font-mono text-[11px] text-base-content/65 tabular-nums">
                    {filteredEntries.length}/{entries.length}
                  </span>
                  <button
                    type="button"
                    aria-label={t('detail.clear_contents_filter', 'Clear file filter')}
                    onClick={() => setFilterText('')}
                    className="btn btn-ghost btn-xs btn-square h-6 min-h-6 w-6 text-base-content/65 hover:text-base-content"
                  >
                    <X className="h-3 w-3" aria-hidden="true" />
                  </button>
                </>
              )}
            </div>
          )}

          <div className="custom-scrollbar max-h-56 overflow-y-auto p-1.5">
            {isLoading ? (
              <div className="flex items-center justify-center gap-2 py-4 text-[11px] text-base-content/60">
                <Loader2 className="h-3.5 w-3.5 animate-spin text-primary" aria-hidden="true" />
                <span>{t('detail.loading_contents')}</span>
              </div>
            ) : entries.length === 0 ? (
              <div className="py-4 text-center text-[11px] text-base-content/60">
                {t('detail.no_contents')}
              </div>
            ) : filteredEntries.length === 0 ? (
              <div className="py-4 text-center text-[11px] text-base-content/60">
                {t('detail.no_contents_match', 'No files match this filter.')}
              </div>
            ) : (
              <TreeBranch
                nodes={treeNodes}
                depth={0}
                totalCount={filteredEntries.length}
                searchActive={Boolean(normalizedQuery)}
                expandedOverrides={expandedOverrides}
                onToggleFolder={handleToggleFolder}
              />
            )}
          </div>
        </div>
      )}
    </div>
  );
}
