import { commands } from '@/shared/api/tauri/bindings';
import type {
  DiscoverGameExecutablesRequest,
  GameExecutableDiscoveryResult,
  ValidateGameExecutableRequest,
} from '@/shared/api/tauri/bindings.gen';

const discoveries = new Map<string, Promise<GameExecutableDiscoveryResult>>();
let worker = Promise.resolve();

function runOnWorker<T>(task: () => Promise<T>): Promise<T> {
  const result = worker.then(task);
  worker = result.then(
    () => undefined,
    () => undefined,
  );
  return result;
}

export function discoverExecutables(request: DiscoverGameExecutablesRequest) {
  const key = JSON.stringify([
    [...request.game_types].sort((a, b) => a - b),
    [...(request.xxmi_roots ?? [])].sort(),
  ]);
  const pending = discoveries.get(key);
  if (pending) return pending;

  const result = runOnWorker(() => commands.discoverGameExecutables(request)).finally(() => {
    discoveries.delete(key);
  });
  discoveries.set(key, result);
  return result;
}

export function validateExecutable(request: ValidateGameExecutableRequest) {
  return runOnWorker(() => commands.validateGameExecutable(request));
}

export function resolveLoaderRoot(path: string) {
  return commands.resolveLoaderRootCmd(path);
}

export function cancelExecutableDiscovery() {
  return commands.cancelGameExecutableDiscovery?.()?.catch(() => undefined);
}
