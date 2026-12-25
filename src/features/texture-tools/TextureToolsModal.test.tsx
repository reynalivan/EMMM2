import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '../../tests/testing/test-utils';
import { TextureToolsModal } from './TextureToolsModal';

const {
  mockInspectBackups,
  mockPreviewBatch,
  mockExecuteBatch,
  mockRestoreBackups,
  mockDeleteBackups,
} = vi.hoisted(() => ({
  mockInspectBackups: vi.fn(),
  mockPreviewBatch: vi.fn(),
  mockExecuteBatch: vi.fn(),
  mockRestoreBackups: vi.fn(),
  mockDeleteBackups: vi.fn(),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    textureToolsInspectBackups: mockInspectBackups,
    textureToolsPreviewBatch: mockPreviewBatch,
    textureToolsExecuteBatch: mockExecuteBatch,
    textureToolsRestoreBackups: mockRestoreBackups,
    textureToolsDeleteBackups: mockDeleteBackups,
    textureToolsCancelBatch: vi.fn(),
  },
}));

const samplePlan = {
  max_dimension: 2048,
  total_found: 2,
  actionable_count: 1,
  skipped_count: 1,
  est_before_vram_bytes: 100 * 1024 * 1024,
  est_after_vram_bytes: 30 * 1024 * 1024,
  est_saved_vram_bytes: 70 * 1024 * 1024,
  est_before_file_bytes: 40 * 1024 * 1024,
  est_after_file_bytes: 12 * 1024 * 1024,
  entries: [
    {
      path: 'E:/Mods/Ayaka/body.dds',
      rel_path: 'body.dds',
      current_width: 4096,
      current_height: 4096,
      target_width: 2048,
      target_height: 2048,
      mipmap_count: 12,
      fourcc: 'DX10',
      dxgi_format: 98,
      file_size_bytes: 32 * 1024 * 1024,
      linear_warning: false,
      role_hint: 'Diffuse',
      skip_reason: null,
      est_before_vram_bytes: 80 * 1024 * 1024,
      est_after_vram_bytes: 10 * 1024 * 1024,
      est_after_file_bytes: 4 * 1024 * 1024,
    },
    {
      path: 'E:/Mods/Ayaka/face.dds',
      rel_path: 'face.dds',
      current_width: 1024,
      current_height: 1024,
      target_width: null,
      target_height: null,
      mipmap_count: 10,
      fourcc: 'DX10',
      dxgi_format: 98,
      file_size_bytes: 8 * 1024 * 1024,
      linear_warning: false,
      role_hint: 'Diffuse',
      skip_reason: 'Already <= 2048px',
      est_before_vram_bytes: 20 * 1024 * 1024,
      est_after_vram_bytes: 20 * 1024 * 1024,
      est_after_file_bytes: 8 * 1024 * 1024,
    },
  ],
};

describe('TextureToolsModal', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockInspectBackups.mockResolvedValue({ file_count: 0, total_bytes: 0 });
    mockPreviewBatch.mockResolvedValue(samplePlan);
    mockExecuteBatch.mockResolvedValue({
      completed: 1,
      skipped: 1,
      failed: 0,
      cancelled: false,
      errors: [],
    });
    mockRestoreBackups.mockResolvedValue(2);
    mockDeleteBackups.mockResolvedValue({ file_count: 2, total_bytes: 48 * 1024 * 1024 });
  });

  it('auto-scans, shows Before/After savings, and requires confirmation before applying', async () => {
    const onChanged = vi.fn();
    render(
      <TextureToolsModal
        open
        gameId="gimi"
        targetPath="E:/Mods/Ayaka"
        initialMaxDim={2048}
        autoScan
        onChanged={onChanged}
        onClose={vi.fn()}
      />,
    );

    const summary = await screen.findByTestId('texture-before-after');
    expect(summary).toHaveTextContent('100 MB');
    expect(summary).toHaveTextContent('30 MB');
    expect(summary).toHaveTextContent('-70 MB (70%)');
    expect(summary).toHaveTextContent('40 MB');
    expect(summary).toHaveTextContent('12 MB');

    const restoreBtn = screen.getByRole('button', { name: /Restore originals/i });
    expect(restoreBtn).toBeDisabled();

    fireEvent.click(screen.getByRole('button', { name: /Optimize \(1\)/i }));
    expect(mockExecuteBatch).not.toHaveBeenCalled();
    expect(screen.getByText('Optimize these textures?')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Optimize & Save' }));
    await waitFor(() =>
      expect(mockExecuteBatch).toHaveBeenCalledWith(
        'gimi',
        expect.any(String),
        'E:/Mods/Ayaka',
        samplePlan.entries,
        expect.objectContaining({
          create_backup: true,
          skip_linear_maps: true,
          encode_bc7_diffuse: true,
        }),
      ),
    );
    await waitFor(() => expect(onChanged).toHaveBeenCalledOnce());
  });

  it('excludes protected linear maps from actionable count and Before/After totals', async () => {
    mockPreviewBatch.mockResolvedValue({
      ...samplePlan,
      actionable_count: 2,
      entries: [
        ...samplePlan.entries,
        {
          path: 'E:/Mods/Ayaka/normal.dds',
          rel_path: 'normal.dds',
          current_width: 4096,
          current_height: 4096,
          target_width: 2048,
          target_height: 2048,
          mipmap_count: 12,
          fourcc: 'DX10',
          dxgi_format: 98,
          file_size_bytes: 20 * 1024 * 1024,
          linear_warning: true,
          role_hint: 'NormalMap',
          skip_reason: null,
          est_before_vram_bytes: 40 * 1024 * 1024,
          est_after_vram_bytes: 10 * 1024 * 1024,
          est_after_file_bytes: 5 * 1024 * 1024,
        },
      ],
    });

    render(
      <TextureToolsModal
        open
        gameId="gimi"
        targetPath="E:/Mods/Ayaka"
        autoScan
        onClose={vi.fn()}
      />,
    );

    const summary = await screen.findByTestId('texture-before-after');
    expect(summary).toHaveTextContent('140 MB');
    expect(summary).toHaveTextContent('70 MB');
    expect(summary).toHaveTextContent('-70 MB (50%)');
    expect(screen.getByText('Protected (safe)')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Optimize \(1\)/i })).toBeInTheDocument();
  });

  it('enables Restore when backups exist and confirms before reverting', async () => {
    const onChanged = vi.fn();
    mockInspectBackups.mockResolvedValue({
      file_count: 2,
      total_bytes: 48 * 1024 * 1024,
    });

    render(
      <TextureToolsModal
        open
        gameId="gimi"
        targetPath="E:/Mods/Ayaka"
        onChanged={onChanged}
        onClose={vi.fn()}
      />,
    );

    const restoreBtn = await screen.findByRole('button', { name: /Restore originals \(2\)/i });
    expect(restoreBtn).not.toBeDisabled();

    fireEvent.click(restoreBtn);
    expect(mockRestoreBackups).not.toHaveBeenCalled();
    expect(screen.getByText('Restore original textures?')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Restore Originals' }));
    await waitFor(() => expect(mockRestoreBackups).toHaveBeenCalledWith('gimi', 'E:/Mods/Ayaka'));
    await waitFor(() => expect(onChanged).toHaveBeenCalledOnce());
  });

  it('confirms before deleting .bak backup files', async () => {
    const onChanged = vi.fn();
    mockInspectBackups.mockResolvedValue({
      file_count: 2,
      total_bytes: 48 * 1024 * 1024,
    });

    render(
      <TextureToolsModal
        open
        gameId="gimi"
        targetPath="E:/Mods/Ayaka"
        onChanged={onChanged}
        onClose={vi.fn()}
      />,
    );

    const deleteBtn = await screen.findByRole('button', { name: /Delete backups/i });
    fireEvent.click(deleteBtn);
    expect(mockDeleteBackups).not.toHaveBeenCalled();
    expect(screen.getByText('Delete backup files?')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Delete Backups' }));
    await waitFor(() => expect(mockDeleteBackups).toHaveBeenCalledWith('gimi', 'E:/Mods/Ayaka'));
    await waitFor(() => expect(onChanged).toHaveBeenCalledOnce());
  });
});
