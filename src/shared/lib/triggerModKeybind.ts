import { commands } from '@/shared/api/tauri/bindings';
import { formatAppError } from '@/shared/lib/appError';
import { toast } from '@/shared/ui/toast';

interface TriggerModKeybindMessages {
  sent: string;
  focusRequired: string;
  failed: string;
}

/**
 * Replays a mod INI keybind via IPC while keeping focus-guard feedback consistent
 * across Keysheet and Dashboard views.
 */
export async function triggerModKeybindWithFeedback(
  gameId: string,
  binding: string,
  messages: TriggerModKeybindMessages,
): Promise<boolean> {
  try {
    await commands.triggerModKeybind(gameId, binding);
    toast.success(messages.sent);
    return true;
  } catch (error) {
    const formatted = formatAppError(error);
    if (
      formatted.includes('active game is not focused') ||
      formatted.includes('NeedsManualReload')
    ) {
      toast.info(messages.focusRequired);
      return false;
    }
    toast.error(messages.failed.replace('{{error}}', formatted));
    return false;
  }
}
