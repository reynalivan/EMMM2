import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { toast } from '@/shared/ui/toast';

/** Returns true only for well-formed http:// or https:// URLs with a non-empty hostname and no embedded userinfo. */
export function isSafeExternalHttpUrl(raw: string): boolean {
  try {
    const parsed = new URL(raw.trim());
    return (
      (parsed.protocol === 'https:' || parsed.protocol === 'http:') &&
      Boolean(parsed.hostname) &&
      !parsed.username &&
      !parsed.password
    );
  } catch {
    return false;
  }
}

/** Validates scheme before opening via OS shell and surfaces IPC errors via toast instead of unhandled rejection. */
export async function openSafeExternalUrl(raw: string): Promise<boolean> {
  const trimmed = raw.trim();
  if (!isSafeExternalHttpUrl(trimmed)) {
    return false;
  }
  try {
    await commands.browserOpenExternally(trimmed);
    return true;
  } catch (err) {
    toast.error(formatAppError(err));
    return false;
  }
}
