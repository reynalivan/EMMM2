const LIBRARY_PREFLIGHT_REMINDER_MS = 24 * 60 * 60 * 1000;

function reminderKey(gameId: string): string {
  return `emmm:library-identification-reminder:${gameId}`;
}

export function isLibraryReminderActive(gameId: string): boolean {
  try {
    const until = Number.parseInt(localStorage.getItem(reminderKey(gameId)) ?? '', 10);
    return Number.isFinite(until) && until > Date.now();
  } catch {
    return false;
  }
}

export function deferLibraryReminder(gameId: string): void {
  try {
    localStorage.setItem(reminderKey(gameId), String(Date.now() + LIBRARY_PREFLIGHT_REMINDER_MS));
  } catch {
    // Reminder persistence is optional; callers continue normally.
  }
}
