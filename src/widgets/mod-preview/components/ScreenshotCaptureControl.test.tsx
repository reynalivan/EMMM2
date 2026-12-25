import { describe, expect, it, vi, beforeEach } from 'vitest';
import { render, screen, waitFor } from '../../../tests/testing/test-utils';
import { ScreenshotCaptureControl } from './ScreenshotCaptureControl';

const commandMocks = vi.hoisted(() => ({
  getScreenshotCaptureStatus: vi.fn(),
  startScreenshotCapture: vi.fn(),
  stopScreenshotCapture: vi.fn().mockResolvedValue(undefined),
  importStagedScreenshot: vi.fn(),
}));

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn().mockResolvedValue(vi.fn()),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: commandMocks,
}));

describe('ScreenshotCaptureControl', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('hydrates capturing state when an active capture session matches the current mod', async () => {
    commandMocks.getScreenshotCaptureStatus.mockResolvedValue({
      active: true,
      game_id: 'gimi',
      mod_path: 'Mods/Ayaka',
      watch_dir: 'C:/Screenshots',
    });

    render(
      <ScreenshotCaptureControl
        gameId="gimi"
        modPath="Mods/Ayaka"
        objectName="Ayaka"
        onCapturedAndSaved={vi.fn()}
      />,
    );

    await waitFor(() =>
      expect(screen.getByRole('button', { name: /Listening/i })).toBeInTheDocument(),
    );
  });
});
