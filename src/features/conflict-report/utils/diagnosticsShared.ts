export const BROKEN_FILE_ISSUE_CODES: ReadonlySet<string> = new Set([
  'ini_empty',
  'ini_unreadable',
  'ini_encoding_error',
  'ini_too_large',
  'asset_corrupt',
  'resource_missing',
  'missing_mod_ini',
]);

export function buildIniIssueKey(issue: {
  code: string;
  file_path?: string | null;
  line?: number | null;
}): string {
  return `${issue.code}:${issue.file_path ?? ''}:${issue.line ?? ''}`;
}

export function joinModsPath(modsRoot: string, relPath: string): string {
  const base = modsRoot.replace(/[\\/]+$/, '');
  const cleanRel = relPath.replace(/^[\\/]+/, '').replace(/\//g, '\\');
  return `${base}\\${cleanRel}`;
}

export function measureVirtualRow<TItemElement extends Element>(
  element: TItemElement,
  entry: ResizeObserverEntry | undefined,
  instance: {
    indexFromElement: (el: TItemElement) => number;
    options: { estimateSize: (index: number) => number };
  },
): number {
  const boxSize = entry?.borderBoxSize?.[0]?.blockSize;
  if (typeof boxSize === 'number' && boxSize > 0) {
    return Math.round(boxSize);
  }
  const rectHeight = element.getBoundingClientRect().height;
  if (rectHeight > 0) {
    return Math.round(rectHeight);
  }
  return instance.options.estimateSize(instance.indexFromElement(element));
}
