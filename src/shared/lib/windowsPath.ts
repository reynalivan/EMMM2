export function formatWindowsPath(path: string | null | undefined): string {
  if (!path) return '';
  const normalized = path.replace(/\//g, '\\');
  const extendedUncPrefix = '\\\\?\\UNC\\';
  const extendedPrefix = '\\\\?\\';

  if (normalized.toLowerCase().startsWith(extendedUncPrefix.toLowerCase())) {
    return `\\\\${normalized.slice(extendedUncPrefix.length)}`;
  }
  if (normalized.startsWith(extendedPrefix)) return normalized.slice(extendedPrefix.length);
  return normalized;
}

export function compactWindowsPath(path: string, prefix = '...'): string {
  const formatted = formatWindowsPath(path);
  const parts = formatted.split(/[\\/]+/).filter(Boolean);
  if (parts.length <= 2) return parts.join('\\') || formatted;
  return `${prefix}\\${parts.slice(-2).join('\\')}`;
}
