import type { AppSettings } from '@/shared/api/tauri/bindings.gen';

function unavailableInAppMode(): never {
  throw new Error('Demo fixtures are unavailable outside the development demo server.');
}

export function getDemoSettings(): AppSettings {
  return unavailableInAppMode();
}
