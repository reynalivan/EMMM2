import i18n from 'i18next';
import { formatWindowsPath } from './windowsPath';

function interpolateFallback(template: string, vars: Record<string, unknown>): string {
  return template.replace(/\{\{(\w+)\}\}/g, (match, key: string) =>
    Object.prototype.hasOwnProperty.call(vars, key) ? String(vars[key]) : match,
  );
}

function tError(key: string, defaultValue: string, vars: Record<string, unknown> = {}): string {
  if (!i18n.isInitialized) {
    return interpolateFallback(defaultValue, vars);
  }
  const translated = i18n.t(`common:errors.${key}`, { defaultValue, ...vars });
  return typeof translated === 'string' && translated.length > 0
    ? translated
    : interpolateFallback(defaultValue, vars);
}

function readPayloadField(payload: unknown, key: string): unknown {
  return typeof payload === 'object' && payload !== null
    ? (payload as Record<string, unknown>)[key]
    : undefined;
}

/** Reads a string field from a loosely typed error payload; `null` when absent or not text. */
function readPayloadString(payload: unknown, key: string): string | null {
  const value = readPayloadField(payload, key);
  return typeof value === 'string' ? value : null;
}

/** Reads a numeric field from a loosely typed error payload; `null` when absent or not a number. */
function readPayloadNumber(payload: unknown, key: string): number | null {
  const value = readPayloadField(payload, key);
  return typeof value === 'number' && Number.isFinite(value) ? value : null;
}

type StructuredError = {
  type: string;
  payload?: unknown;
};

export type FileInUsePayload = {
  path: string;
  processes: string[];
  recoveryId?: string;
};

type MissingModsPayload = {
  count: number;
  paths: string[];
};

export type ArchiveErrorKind = 'dictionary_too_large' | 'unsupported_compression';

function isArchiveErrorKind(value: unknown): value is ArchiveErrorKind {
  return value === 'dictionary_too_large' || value === 'unsupported_compression';
}

function normalizeStructuredError(value: unknown): StructuredError | null {
  if (!value) {
    return null;
  }

  if (typeof value === 'string') {
    const trimmed = value.trim();
    if (!trimmed.startsWith('{')) {
      return null;
    }

    try {
      return normalizeStructuredError(JSON.parse(trimmed));
    } catch {
      return null;
    }
  }

  if (value instanceof Error) {
    const fromMessage = normalizeStructuredError(value.message);
    if (fromMessage) {
      return fromMessage;
    }

    return null;
  }

  if (typeof value !== 'object') {
    return null;
  }

  const record = value as Record<string, unknown>;
  if (typeof record.type === 'string') {
    return {
      type: record.type,
      payload: record.payload,
    };
  }

  const entries = Object.entries(record);
  if (entries.length !== 1) {
    return null;
  }

  const [type, payload] = entries[0];
  return { type, payload };
}

/** Identifies a failed diagnostic before any recovery mutation was attempted. */
export class FileLockDiagnosticError extends Error {
  private constructor(readonly cause: unknown) {
    super(formatAppError(cause));
    this.name = 'FileLockDiagnosticError';
  }

  static fromIo(error: unknown): FileLockDiagnosticError | null {
    let structured = normalizeStructuredError(error);
    while (
      structured &&
      ['App', 'Collection', 'RuntimeState', 'Metadata'].includes(structured.type)
    ) {
      structured = normalizeStructuredError(structured.payload);
    }
    return structured?.type === 'Io' ? new FileLockDiagnosticError(error) : null;
  }
}

export function isExplorerSnapshotExpired(error: unknown): boolean {
  return normalizeStructuredError(error)?.type === 'ExplorerSnapshotExpired';
}

function formatBrowserErrorPayload(payload: unknown): string | null {
  if (typeof payload === 'string') {
    switch (payload) {
      case 'WindowUnavailable':
        return 'Browser window is unavailable.';
      case 'QueueClosed':
        return 'Download queue is closed.';
      case 'QueueFull':
        return 'Download queue is full.';
      case 'DownloadAlreadyActive':
        return 'Download is already active.';
      case 'DownloadConfirmationUnavailable':
        return 'Download confirmation is unavailable.';
      default:
        return payload || null;
    }
  }

  const nested = normalizeStructuredError(payload);
  if (!nested) {
    return null;
  }

  switch (nested.type) {
    case 'Download':
    case 'InvalidUrl':
    case 'InvalidSetting':
    case 'Import':
    case 'Io':
    case 'Db':
      return typeof nested.payload === 'string' && nested.payload ? nested.payload : nested.type;
    case 'WebviewNotFound':
      return typeof nested.payload === 'object' && nested.payload
        ? `Webview not found: ${String((nested.payload as Record<string, unknown>).label ?? '')}`
        : 'Webview not found';
    case 'JobIncomplete':
      return typeof nested.payload === 'object' && nested.payload
        ? `Download job incomplete (missing ${String((nested.payload as Record<string, unknown>).field ?? 'field')})`
        : 'Download job incomplete';
    default:
      return typeof nested.payload === 'string' && nested.payload ? nested.payload : nested.type;
  }
}

function formatStructuredPayload(error: StructuredError): string | null {
  switch (error.type) {
    case 'App':
    case 'Collection':
    case 'RuntimeState':
    case 'Metadata': {
      const nested = normalizeStructuredError(error.payload);
      return nested ? formatStructuredPayload(nested) : null;
    }
    case 'Browser':
      return formatBrowserErrorPayload(error.payload);
    case 'Scanner': {
      if (typeof error.payload === 'string' && error.payload) {
        return error.payload;
      }
      const nested = normalizeStructuredError(error.payload);
      if (nested && typeof nested.payload === 'string' && nested.payload) {
        return nested.payload;
      }
      return null;
    }
    case 'Validation':
    case 'Db':
    case 'Io':
    case 'Internal':
    case 'Security':
    case 'NotFound':
      return typeof error.payload === 'string' ? error.payload : error.type;
    case 'ExplorerSnapshotExpired': {
      const fallback = 'The folder listing changed. Reload it and select the mods again.';
      const translated = i18n.t('common:errors.explorer_snapshot_expired', {
        defaultValue: fallback,
      });
      return typeof translated === 'string' && translated.length > 0 ? translated : fallback;
    }
    case 'PathBusy': {
      const path = readPayloadString(error.payload, 'path');
      return path === null
        ? tError('path_busy_generic', 'Path is busy and cannot be renamed right now')
        : tError('path_busy', 'Path is busy and cannot be renamed right now: {{path}}', {
            path: formatWindowsPath(path),
          });
    }
    case 'RuntimePathNotFound': {
      const target = readPayloadString(error.payload, 'target');
      return target === null
        ? tError('runtime_path_not_found_generic', 'Runtime path not found')
        : tError('runtime_path_not_found', 'Runtime path not found: {{target}}', { target });
    }
    case 'DuplicateName': {
      const name = readPayloadString(error.payload, 'name');
      return name === null
        ? tError('duplicate_name_generic', 'Collection name already exists for this game')
        : tError('duplicate_name', "Collection name '{{name}}' already exists for this game", {
            name,
          });
    }
    case 'MissingMods': {
      const count = readPayloadNumber(error.payload, 'count');
      return count === null
        ? tError('missing_mods_generic', 'Missing mods on disk')
        : tError('missing_mods', 'Missing mods on disk: {{count}} mod(s) not found', { count });
    }
    case 'NoModsPath': {
      const gameId = readPayloadString(error.payload, 'game_id');
      return gameId === null
        ? tError('no_mods_path_generic', 'Game has no mods path configured')
        : tError('no_mods_path', "Game '{{gameId}}' has no mods path configured", { gameId });
    }
    case 'GameNotFound': {
      const gameId = readPayloadString(error.payload, 'game_id');
      return gameId === null
        ? tError('game_not_found_generic', 'Game not found')
        : tError('game_not_found', "Game '{{gameId}}' not found", { gameId });
    }
    case 'RenameFailed': {
      const path = readPayloadString(error.payload, 'path');
      return path === null
        ? tError('rename_failed_generic', 'Rename failed')
        : tError('rename_failed', "Rename failed for '{{path}}': {{error}}", {
            path: formatWindowsPath(path),
            error: readPayloadString(error.payload, 'error') ?? '',
          });
    }
    case 'PartialRenameFailed': {
      const succeeded = readPayloadNumber(error.payload, 'succeeded');
      const failed = readPayloadNumber(error.payload, 'failed');
      return succeeded === null && failed === null
        ? tError('partial_rename_failed_generic', 'Batch rename partially failed')
        : tError(
            'partial_rename_failed',
            'Batch rename partially failed: {{succeeded}} succeeded, {{failed}} failed',
            { succeeded: succeeded ?? 0, failed: failed ?? 0 },
          );
    }
    case 'FileLock':
    case 'FileInUse': {
      const path = readPayloadString(error.payload, 'path');
      return path === null
        ? tError('file_in_use_generic', 'File is in use by another process')
        : tError('file_in_use', 'File is in use: {{path}}', { path: formatWindowsPath(path) });
    }
    case 'ArchiveUnsupported': {
      const kind = extractArchiveErrorKind(error);
      return kind
        ? tError('archive_unsupported', 'Archive extraction is unsupported: {{kind}}', { kind })
        : tError('archive_unsupported_generic', 'Archive extraction is unsupported');
    }
    case 'ArchivePasswordRequired':
      return typeof error.payload === 'string' && error.payload
        ? error.payload
        : i18n.t('common:errors.archive_password_required', {
            defaultValue: 'This archive requires a password.',
          });
    case 'ArchivePasswordIncorrect':
      return typeof error.payload === 'string' && error.payload
        ? error.payload
        : i18n.t('common:errors.archive_password_incorrect', {
            defaultValue: 'The archive password is incorrect.',
          });
    case 'ObjectHasMods':
      return typeof error.payload === 'number'
        ? tError('object_has_mods', 'Object still has {{count}} assigned mod(s).', {
            count: error.payload,
          })
        : tError('object_has_mods_generic', 'Object still has assigned mods.');
    case 'Cancelled':
      return tError('cancelled', 'Operation cancelled.');
    default:
      return null;
  }
}

export type ArchivePasswordErrorKind = 'password_required' | 'password_incorrect';

export function extractArchivePasswordErrorKind(error: unknown): ArchivePasswordErrorKind | null {
  const structured = normalizeStructuredError(error);
  if (structured?.type === 'ArchivePasswordRequired') return 'password_required';
  if (structured?.type === 'ArchivePasswordIncorrect') return 'password_incorrect';
  return null;
}

export function extractArchiveErrorKind(error: unknown): ArchiveErrorKind | null {
  const structured = normalizeStructuredError(error);
  if (!structured || structured.type !== 'ArchiveUnsupported') {
    return null;
  }
  if (typeof structured.payload !== 'object' || structured.payload === null) {
    return null;
  }
  const reason = (structured.payload as Record<string, unknown>).reason;
  return isArchiveErrorKind(reason) ? reason : null;
}

export function archiveErrorKindFromStoredMessage(message: string | null): ArchiveErrorKind | null {
  if (!message) return null;
  const normalized = message.trim().toLowerCase();
  if (
    normalized === 'dictionary_too_large' ||
    (normalized.includes('declared dictionary size') && normalized.includes('not supported'))
  ) {
    return 'dictionary_too_large';
  }
  if (normalized === 'unsupported_compression') {
    return 'unsupported_compression';
  }
  return null;
}

export function extractFileInUsePayload(error: unknown): FileInUsePayload | null {
  const structured = normalizeStructuredError(error);
  if (structured && ['App', 'Collection', 'RuntimeState', 'Metadata'].includes(structured.type)) {
    return extractFileInUsePayload(structured.payload);
  }
  if (!structured || !['FileInUse', 'PathBusy', 'FileLock'].includes(structured.type)) {
    return null;
  }

  if (!structured.payload || typeof structured.payload !== 'object') {
    return null;
  }

  const payload = structured.payload as Record<string, unknown>;
  if (structured.type === 'FileLock') {
    return typeof payload.path === 'string' && typeof payload.recovery_id === 'string'
      ? { path: payload.path, processes: [], recoveryId: payload.recovery_id }
      : null;
  }
  if (structured.type === 'PathBusy') {
    return typeof payload.path === 'string' ? { path: payload.path, processes: [] } : null;
  }
  if (typeof payload.path !== 'string' || !Array.isArray(payload.processes)) {
    return null;
  }

  const processes = payload.processes.filter((entry): entry is string => typeof entry === 'string');

  return {
    path: payload.path,
    processes,
  };
}

export function extractMissingModsPayload(error: unknown): MissingModsPayload | null {
  const structured = normalizeStructuredError(error);
  if (!structured || structured.type !== 'MissingMods') {
    return null;
  }

  if (!structured.payload || typeof structured.payload !== 'object') {
    return null;
  }

  const payload = structured.payload as Record<string, unknown>;
  if (!Array.isArray(payload.paths)) {
    return null;
  }

  const paths = payload.paths.filter((entry): entry is string => typeof entry === 'string');
  const countValue = payload.count;
  const count =
    typeof countValue === 'number' && Number.isFinite(countValue) ? countValue : paths.length;

  return {
    count,
    paths,
  };
}

export function formatAppError(error: unknown): string {
  const structured = normalizeStructuredError(error);
  const structuredMessage = structured ? formatStructuredPayload(structured) : null;
  if (structuredMessage) {
    return structuredMessage;
  }

  if (error instanceof Error && error.message) {
    return error.message;
  }

  if (typeof error === 'string') {
    return error;
  }

  if (error && typeof error === 'object') {
    const record = error as Record<string, unknown>;
    if (typeof record.message === 'string' && record.message) {
      return record.message;
    }
    if (typeof record.error === 'string' && record.error) {
      return record.error;
    }
  }

  return 'Unexpected error';
}
