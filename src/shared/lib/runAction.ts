import { formatAppError } from './appError';

export async function runWithBusy<T>(
  setBusy: (busy: boolean) => void,
  action: () => Promise<T>,
  onError: (message: string) => void,
): Promise<T | undefined> {
  setBusy(true);
  try {
    return await action();
  } catch (err) {
    onError(formatAppError(err));
    return undefined;
  } finally {
    setBusy(false);
  }
}
