export { adoptOpenedBrowserTab } from './lib/adoptOpenedBrowserTab';
export {
  clearDownloadSpeedEntry,
  extractDownloadDomain,
  formatDownloadTimestamp,
  formatRemainingEta,
  getDownloadDiskSpeedBps,
  getDownloadSpeedBps,
  recordDownloadProgressSample,
  resetDownloadSpeedHistory,
  resetDownloadSpeedTracker,
  sampleAggregateDownloadSpeed,
} from './lib/downloadMetrics';
export { downloadsQueryKey } from './model/downloads';
export type { BrowserDownloadItem, DownloadStatus } from './model/downloads';
export { createNewBrowserTab, useBrowserStore } from './model/useBrowserStore';
export type { BrowserSession, BrowserTab } from './model/useBrowserStore';
