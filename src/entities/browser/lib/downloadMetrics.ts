import type { BrowserDownloadItem } from '../model/downloads';

const SPEED_SAMPLE_WINDOW_MS = 1000;
const MAX_SPARKLINE_SAMPLES = 24;
const STALE_SPEED_TIMEOUT_MS = 2500;

interface TransferRateEntry {
  bytesReceived: number;
  diskBytesWritten: number;
  updatedAt: number;
  bytesPerSecond: number;
  diskBytesPerSecond: number;
}

const perDownloadRates = new Map<string, TransferRateEntry>();
const speedHistory: number[] = Array(MAX_SPARKLINE_SAMPLES).fill(0);
const diskHistory: number[] = Array(MAX_SPARKLINE_SAMPLES).fill(0);
let lastHistoryBucketAt = 0;

/** Records a byte progress update and updates smoothed network & disk bytes/sec for that transfer. */
export function recordDownloadProgressSample(
  id: string,
  bytesReceived: number,
  now = Date.now(),
  diskBytesWritten = bytesReceived,
): void {
  const prev = perDownloadRates.get(id);
  if (!prev) {
    perDownloadRates.set(id, {
      bytesReceived,
      diskBytesWritten,
      updatedAt: now,
      bytesPerSecond: 0,
      diskBytesPerSecond: 0,
    });
    return;
  }

  const elapsedMs = now - prev.updatedAt;
  if (elapsedMs < 150) {
    return;
  }

  const deltaBytes = Math.max(0, bytesReceived - prev.bytesReceived);
  const instantRate = (deltaBytes * 1000) / elapsedMs;
  const smoothed =
    prev.bytesPerSecond > 0 ? prev.bytesPerSecond * 0.45 + instantRate * 0.55 : instantRate;

  const deltaDisk = Math.max(0, diskBytesWritten - prev.diskBytesWritten);
  const instantDiskRate = (deltaDisk * 1000) / elapsedMs;
  const smoothedDisk =
    prev.diskBytesPerSecond > 0
      ? prev.diskBytesPerSecond * 0.45 + instantDiskRate * 0.55
      : instantDiskRate;

  perDownloadRates.set(id, {
    bytesReceived,
    diskBytesWritten,
    updatedAt: now,
    bytesPerSecond: Number.isFinite(smoothed) ? smoothed : 0,
    diskBytesPerSecond: Number.isFinite(smoothedDisk) ? smoothedDisk : 0,
  });
}

export function clearDownloadSpeedEntry(id: string): void {
  perDownloadRates.delete(id);
}

/** Returns current bytes/sec for an active transfer, decaying to 0 if stalled. */
export function getDownloadSpeedBps(id: string, now = Date.now()): number {
  const entry = perDownloadRates.get(id);
  if (!entry || now - entry.updatedAt > STALE_SPEED_TIMEOUT_MS) {
    return 0;
  }
  return entry.bytesPerSecond;
}

/** Returns current disk write bytes/sec for an active transfer, decaying to 0 if stalled. */
export function getDownloadDiskSpeedBps(id: string, now = Date.now()): number {
  const entry = perDownloadRates.get(id);
  if (!entry || now - entry.updatedAt > STALE_SPEED_TIMEOUT_MS) {
    return 0;
  }
  return entry.diskBytesPerSecond;
}

/** Samples total active network and disk throughput at ~1Hz into the compact sparkline buffers. */
export function sampleAggregateDownloadSpeed(
  downloads: ReadonlyArray<BrowserDownloadItem>,
  now = Date.now(),
): { totalBps: number; totalDiskBps: number; history: number[]; diskHistory: number[] } {
  let totalBps = 0;
  let totalDiskBps = 0;
  for (const item of downloads) {
    if (item.status === 'in_progress') {
      totalBps += getDownloadSpeedBps(item.id, now);
      totalDiskBps += getDownloadDiskSpeedBps(item.id, now);
    } else {
      perDownloadRates.delete(item.id);
    }
  }

  if (now - lastHistoryBucketAt >= SPEED_SAMPLE_WINDOW_MS) {
    speedHistory.push(totalBps);
    diskHistory.push(totalDiskBps);
    if (speedHistory.length > MAX_SPARKLINE_SAMPLES) {
      speedHistory.shift();
    }
    if (diskHistory.length > MAX_SPARKLINE_SAMPLES) {
      diskHistory.shift();
    }
    lastHistoryBucketAt = now;
  }

  return {
    totalBps,
    totalDiskBps,
    history: [...speedHistory],
    diskHistory: [...diskHistory],
  };
}

/** Clears sparkline timelines without dropping per-transfer rate entries (used on tab visibility restore). */
export function resetDownloadSpeedHistory(): void {
  speedHistory.fill(0);
  diskHistory.fill(0);
  lastHistoryBucketAt = 0;
}

/** Resets in-memory speed state (for deterministic unit tests). */
export function resetDownloadSpeedTracker(): void {
  perDownloadRates.clear();
  resetDownloadSpeedHistory();
}

/** Formats remaining transfer ETA (e.g. `14s`, `3m 20s`, `1h 05m`). */
export function formatRemainingEta(bytesRemaining: number, bytesPerSecond: number): string | null {
  if (bytesRemaining <= 0 || bytesPerSecond <= 1) return null;
  const totalSeconds = Math.ceil(bytesRemaining / bytesPerSecond);
  if (totalSeconds < 60) return `${totalSeconds}s`;
  const minutes = Math.floor(totalSeconds / 60);
  const seconds = totalSeconds % 60;
  if (minutes < 60) return `${minutes}m ${seconds.toString().padStart(2, '0')}s`;
  const hours = Math.floor(minutes / 60);
  const remMinutes = minutes % 60;
  return `${hours}h ${remMinutes.toString().padStart(2, '0')}m`;
}

/** Extracts safe hostname for subtle row provenance display. */
export function extractDownloadDomain(sourceUrl: string | null | undefined): string | null {
  if (!sourceUrl) return null;
  try {
    return new URL(sourceUrl).hostname || null;
  } catch {
    return null;
  }
}

/** Formats compact clock/date string for row timestamps without heavy dependencies. */
export function formatDownloadTimestamp(iso: string | null | undefined): string | null {
  if (!iso) return null;
  const parsed = new Date(iso);
  if (Number.isNaN(parsed.getTime())) return null;
  return parsed.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
}
