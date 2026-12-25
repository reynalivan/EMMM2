import { describe, expect, it, vi, beforeEach } from 'vitest';
import { render, screen, fireEvent, waitFor } from '@testing-library/react';
import { BulkModStudioModal } from './BulkModStudioModal';
import { commands } from '@/shared/api/tauri/bindings';

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, params?: Record<string, unknown>) =>
      params ? `${key}:${JSON.stringify(params)}` : key,
  }),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    glossySkinPreview: vi.fn(),
    glossySkinApply: vi.fn(),
    glossySkinRevert: vi.fn(),
  },
}));

vi.mock('@/shared/ui/toast', () => ({
  toast: {
    success: vi.fn(),
    error: vi.fn(),
    info: vi.fn(),
  },
}));

describe('BulkModStudioModal', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('applies selected level to all targeted mods sequentially', async () => {
    vi.mocked(commands.glossySkinPreview).mockResolvedValue({
      game_type: 0,
      supported: true,
      unsupported_reason: null,
      has_any_backup: false,
      has_own_face_diffuse: true,
      auto_face_available: false,
      auto_face_source: null,
      auto_face_hash: null,
      active_state: null,
      entries: [
        {
          rel_path: 'BodyLightMap.dds',
          target_kind: 'gimi_light_map',
          paired_diffuse_rel_path: null,
          width: 2048,
          height: 2048,
          skin_coverage_pct: 30,
          has_backup: false,
          recommended: true,
          mask_preview_data_url: null,
        },
      ],
    });
    vi.mocked(commands.glossySkinApply).mockResolvedValue({
      applied: 1,
      skipped: 0,
      failed: 0,
      errors: [],
      warnings: [],
    });

    const onMutated = vi.fn();
    render(
      <BulkModStudioModal
        targets={[
          { gameId: 'gi-1', folderPath: 'C:/mods/A', folderName: 'Mod A' },
          { gameId: 'gi-1', folderPath: 'C:/mods/B', folderName: 'Mod B' },
        ]}
        onClose={vi.fn()}
        onMutated={onMutated}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: /glossy_skin\.bulk_apply_all/ }));

    await waitFor(() => {
      expect(commands.glossySkinApply).toHaveBeenCalledTimes(2);
      expect(onMutated).toHaveBeenCalledTimes(2);
    });
  });

  it('reverts all targeted mods when Normal is selected', async () => {
    vi.mocked(commands.glossySkinRevert).mockResolvedValue({
      restored: 1,
      failed: 0,
      errors: [],
    });

    render(
      <BulkModStudioModal
        targets={[
          { gameId: 'gi-1', folderPath: 'C:/mods/A', folderName: 'Mod A' },
          { gameId: 'gi-1', folderPath: 'C:/mods/B', folderName: 'Mod B' },
        ]}
        onClose={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.levels.off' }));
    fireEvent.click(screen.getByRole('button', { name: 'glossy_skin.bulk_revert_all' }));

    await waitFor(() => {
      expect(commands.glossySkinRevert).toHaveBeenCalledTimes(2);
    });
  });
});
