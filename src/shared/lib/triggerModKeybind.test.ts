import { beforeEach, describe, expect, it, vi } from 'vitest';
import { triggerModKeybindWithFeedback } from './triggerModKeybind';

const mocks = vi.hoisted(() => ({
  triggerModKeybind: vi.fn(),
  success: vi.fn(),
  info: vi.fn(),
  error: vi.fn(),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    triggerModKeybind: (...args: unknown[]) => mocks.triggerModKeybind(...args),
  },
}));

vi.mock('@/shared/ui/toast', () => ({
  toast: {
    success: (...args: unknown[]) => mocks.success(...args),
    info: (...args: unknown[]) => mocks.info(...args),
    error: (...args: unknown[]) => mocks.error(...args),
  },
}));

describe('triggerModKeybindWithFeedback', () => {
  const messages = {
    sent: 'Triggered K',
    focusRequired: 'Focus game first',
    failed: 'Failed: {{error}}',
  };

  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('calls IPC and shows success toast when focused game receives chord', async () => {
    mocks.triggerModKeybind.mockResolvedValueOnce(undefined);

    const ok = await triggerModKeybindWithFeedback('game-1', 'K', messages);

    expect(ok).toBe(true);
    expect(mocks.triggerModKeybind).toHaveBeenCalledWith('game-1', 'K');
    expect(mocks.success).toHaveBeenCalledWith('Triggered K');
  });

  it('shows focus guidance info toast when game window is unfocused', async () => {
    mocks.triggerModKeybind.mockRejectedValueOnce(
      new Error('NeedsManualReload: active game is not focused'),
    );

    const ok = await triggerModKeybindWithFeedback('game-1', 'K', messages);

    expect(ok).toBe(false);
    expect(mocks.info).toHaveBeenCalledWith('Focus game first');
    expect(mocks.error).not.toHaveBeenCalled();
  });

  it('shows error toast for non-focus failures', async () => {
    mocks.triggerModKeybind.mockRejectedValueOnce(new Error('Mouse key cannot be replayed'));

    const ok = await triggerModKeybindWithFeedback('game-1', 'VK_LBUTTON', messages);

    expect(ok).toBe(false);
    expect(mocks.error).toHaveBeenCalledWith('Failed: Mouse key cannot be replayed');
  });
});
