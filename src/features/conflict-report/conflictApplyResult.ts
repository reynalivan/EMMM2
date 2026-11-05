import type { BulkResult } from '@/shared/api/tauri/bindings.gen';
import { formatWindowsPath } from '@/shared/lib/windowsPath';

function pathKey(path: string): string {
  return formatWindowsPath(path)
    .replace(/[\\]+$/, '')
    .toLocaleLowerCase();
}

export function confirmedDisabledPaths(paths: readonly string[], result: BulkResult): string[] {
  const successes = new Set(result.success.map(pathKey));
  const rewritten = new Set(result.path_rewrites.map((item) => pathKey(item.old_path)));
  const failures = new Set(result.failures.map((item) => pathKey(item.path)));
  return paths.filter(
    (path) =>
      !failures.has(pathKey(path)) &&
      (successes.has(pathKey(path)) || rewritten.has(pathKey(path))),
  );
}

export function isConflictGroupResolved(
  modPaths: readonly string[],
  remainingGroups: readonly { modPaths: readonly string[] }[],
): boolean {
  const members = new Set(modPaths);
  return !remainingGroups.some(
    (group) => group.modPaths.filter((path) => members.has(path)).length > 1,
  );
}
