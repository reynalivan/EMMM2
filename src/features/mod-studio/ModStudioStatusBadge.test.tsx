import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { commands } from '@/shared/api/tauri/bindings';
import { ModStudioStatusBadge } from './ModStudioStatusBadge';

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, params?: Record<string, unknown>) =>
      params ? `${key}:${JSON.stringify(params)}` : key,
  }),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    glossySkinStatus: vi.fn(),
    bodyShapeStatus: vi.fn(),
  },
}));

function renderBadge(props: Partial<Parameters<typeof ModStudioStatusBadge>[0]> = {}) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={queryClient}>
      <ModStudioStatusBadge
        gameId="ef-1"
        gameType={4}
        folderPath="C:/mods/EndfieldChar"
        folderName="EndfieldChar"
        enabled
        {...props}
      />
    </QueryClientProvider>,
  );
}

describe('ModStudioStatusBadge', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('renders for EFMI (gameType === 4), detects chest_jiggle > 0 & V3 active parts, and uses text-primary-content', async () => {
    vi.mocked(commands.glossySkinStatus).mockResolvedValue({
      preset: 'none',
      grainy: false,
      red_intensity: 0,
      blue_sharpness: 0,
      skin_highlight_intensity: 50,
      stocking_sheer: 60,
      recolor: { target: 'off', preset: 'blue', target_hex: '#3b82f6', strength: 0 },
      recolor_layers: [{ target: 'hair', preset: 'sakura', target_hex: '#f49cb8', strength: 85 }],
    });
    vi.mocked(commands.bodyShapeStatus).mockResolvedValue({
      chest: 0,
      waist_belly: 0,
      hips: 0,
      thighs: 0,
      chest_jiggle: 45,
    });

    renderBadge({ prominent: true });

    const btn = await screen.findByRole('button', { name: 'glossy_skin.title' });
    expect(btn.className).toContain('text-primary-content');
    expect(btn.className).not.toContain('text-white');

    await waitFor(() => {
      const parts = screen.getByTestId('mod-studio-active-parts');
      expect(parts.textContent).toContain('glossy_skin.highlight_badge:{"pct":50}');
      expect(parts.textContent).toContain('glossy_skin.stocking_badge:{"pct":60}');
      expect(parts.textContent).toContain('glossy_skin.recolor_badge');
      expect(parts.textContent).toContain('glossy_skin.tab_body_shape');
    });
  });

  it('hides badge for unsupported gameType (WWMI = 2)', () => {
    const { container } = renderBadge({ gameType: 2 });
    expect(container.firstChild).toBeNull();
  });
});
