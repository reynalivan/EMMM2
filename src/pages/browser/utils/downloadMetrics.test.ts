import { beforeEach, describe, expect, it } from 'vitest';
import {
  extractDownloadDomain,
  formatRemainingEta,
  getDownloadDiskSpeedBps,
  getDownloadSpeedBps,
  recordDownloadProgressSample,
  resetDownloadSpeedHistory,
  resetDownloadSpeedTracker,
  sampleAggregateDownloadSpeed,
} from '@/entities/browser';
import type { BrowserDownloadItem } from '../types';

const activeItem: BrowserDownloadItem = {
  id: 'dl-1',
  game_id: 'game-1',
  session_id: null,
  filename: 'pack.zip',
  file_path: 'C:/Downloads/pack.zip',
  source_url: 'https://cdn.gamebanana.com/dl/pack.zip',
  status: 'in_progress',
  bytes_total: 10_000_000,
  bytes_received: 0,
  error_msg: null,
  can_resume: true,
  tab_label: 'tab-1',
  queue_order: 1,
  started_at: '2026-12-18T10:00:00Z',
  finished_at: null,
};

describe('downloadMetrics', () => {
  beforeEach(() => {
    resetDownloadSpeedTracker();
  });

  it('computes smoothed transfer speed, aggregate sparkline sample, and ETA', () => {
    recordDownloadProgressSample('dl-1', 0, 1000);
    recordDownloadProgressSample('dl-1', 1_000_000, 2000);

    const speed = getDownloadSpeedBps('dl-1', 2100);
    expect(speed).toBeGreaterThan(900_000);

    const aggregate = sampleAggregateDownloadSpeed([activeItem], 2100);
    expect(aggregate.totalBps).toBe(speed);
    expect(aggregate.history[aggregate.history.length - 1]).toBe(speed);
    expect(formatRemainingEta(9_000_000, 1_000_000)).toBe('9s');
    expect(extractDownloadDomain('https://cdn.gamebanana.com/dl/pack.zip')).toBe(
      'cdn.gamebanana.com',
    );
  });

  it('decays stale speeds back to zero after timeout', () => {
    recordDownloadProgressSample('dl-1', 0, 1000);
    recordDownloadProgressSample('dl-1', 500_000, 2000);
    expect(getDownloadSpeedBps('dl-1', 10_000)).toBe(0);
  });

  it('tracks separate disk throughput and resets sparkline timelines on visibility restore', () => {
    recordDownloadProgressSample('dl-1', 0, 1000, 0);
    recordDownloadProgressSample('dl-1', 1_000_000, 2000, 400_000);

    const diskSpeed = getDownloadDiskSpeedBps('dl-1', 2100);
    expect(diskSpeed).toBeGreaterThan(350_000);
    expect(diskSpeed).toBeLessThan(getDownloadSpeedBps('dl-1', 2100));

    const sample = sampleAggregateDownloadSpeed([activeItem], 2100);
    expect(sample.diskHistory[sample.diskHistory.length - 1]).toBe(diskSpeed);

    resetDownloadSpeedHistory();
    const afterReset = sampleAggregateDownloadSpeed([], 2200);
    expect(afterReset.history.every((value) => value === 0)).toBe(true);
    expect(afterReset.diskHistory.every((value) => value === 0)).toBe(true);
  });
});
