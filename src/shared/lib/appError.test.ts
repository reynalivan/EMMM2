import { describe, expect, it } from 'vitest';
import {
  extractFileInUsePayload,
  FileLockDiagnosticError,
  formatAppError,
  isExplorerSnapshotExpired,
} from './appError';

describe('formatAppError', () => {
  it('marks only structured I/O diagnostic failures and retains their original cause', () => {
    const cause = { type: 'App', payload: { type: 'Io', payload: 'Cannot inspect resource.' } };
    const diagnostic = FileLockDiagnosticError.fromIo(cause);
    expect(diagnostic).toBeInstanceOf(FileLockDiagnosticError);
    expect(diagnostic?.cause).toBe(cause);
    expect(formatAppError(diagnostic)).toBe('Cannot inspect resource.');
    expect(
      FileLockDiagnosticError.fromIo({ type: 'Validation', payload: 'Folder changed.' }),
    ).toBeNull();
    expect(FileLockDiagnosticError.fromIo(new Error('Rollback failed.'))).toBeNull();
  });
  it('unwraps collection lock errors and preserves the recovery capability', () => {
    expect(
      extractFileInUsePayload({
        type: 'Collection',
        payload: { type: 'FileLock', payload: { path: 'C:/Mods/A', recovery_id: 'recovery' } },
      }),
    ).toEqual({ path: 'C:/Mods/A', processes: [], recoveryId: 'recovery' });
  });
  it('keeps PathBusy actionable even without identified processes', () => {
    expect(
      extractFileInUsePayload({ type: 'PathBusy', payload: { path: 'C:/Mods/Blue' } }),
    ).toEqual({ path: 'C:/Mods/Blue', processes: [] });
  });
  it('formats an expired explorer snapshot as an actionable error', () => {
    expect(formatAppError({ type: 'ExplorerSnapshotExpired' })).toBe(
      'The folder listing changed. Reload it and select the mods again.',
    );
    expect(isExplorerSnapshotExpired('{"type":"ExplorerSnapshotExpired"}')).toBe(true);
  });

  it('formats BrowserError variants cleanly without [object Object]', () => {
    expect(formatAppError({ type: 'Browser', payload: { Download: 'HTTP 403 Forbidden' } })).toBe(
      'HTTP 403 Forbidden',
    );
    expect(formatAppError({ type: 'Browser', payload: 'QueueFull' })).toBe(
      'Download queue is full.',
    );
    expect(
      formatAppError({ type: 'Browser', payload: { WebviewNotFound: { label: 'tab-1' } } }),
    ).toBe('Webview not found: tab-1');
    expect(formatAppError({ message: 'Plain object error message' })).toBe(
      'Plain object error message',
    );
  });

  it('formats structured payloads with typed fields and generic fallbacks', () => {
    expect(formatAppError({ type: 'MissingMods', payload: { count: 3 } })).toBe(
      'Missing mods on disk: 3 mod(s) not found',
    );
    expect(formatAppError({ type: 'MissingMods', payload: {} })).toBe('Missing mods on disk');
    expect(formatAppError({ type: 'GameNotFound', payload: { game_id: 'gimi' } })).toBe(
      "Game 'gimi' not found",
    );
    expect(
      formatAppError({ type: 'PartialRenameFailed', payload: { succeeded: 2, failed: 1 } }),
    ).toBe('Batch rename partially failed: 2 succeeded, 1 failed');
    expect(formatAppError({ type: 'ObjectHasMods', payload: 4 })).toBe(
      'Object still has 4 assigned mod(s).',
    );
    expect(formatAppError({ type: 'Cancelled' })).toBe('Operation cancelled.');
    expect(formatAppError({ type: 'RuntimePathNotFound', payload: { target: 'x' } })).toBe(
      'Runtime path not found: x',
    );
  });
});
