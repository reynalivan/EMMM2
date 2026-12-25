export type LogLevel = 'INFO' | 'WARN' | 'ERROR';
export type LogLevelFilter = 'ALL' | LogLevel;

export const OPEN_LOG_DRAWER_EVENT = 'emmm:open-log-drawer';

export function detectLogLevel(line: string): LogLevel | null {
  const upper = line.toUpperCase();
  if (upper.includes('[ERROR]') || upper.includes(' ERROR ')) {
    return 'ERROR';
  }
  if (upper.includes('[WARN]') || upper.includes(' WARN ')) {
    return 'WARN';
  }
  if (upper.includes('[INFO]') || upper.includes(' INFO ')) {
    return 'INFO';
  }
  return null;
}

export function logLevelToneClass(line: string): string {
  const level = detectLogLevel(line);
  if (level === 'ERROR') {
    return 'text-error';
  }
  if (level === 'WARN') {
    return 'text-warning';
  }
  return 'text-base-content/85';
}
