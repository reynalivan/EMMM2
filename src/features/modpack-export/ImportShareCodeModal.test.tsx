import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { ImportShareCodeModal } from './ImportShareCodeModal';

const decodeMock = vi.fn();
const getDetailMock = vi.fn();

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    decodeModpackShareCode: (...args: unknown[]) => decodeMock(...args),
    discoverGetModDetail: (...args: unknown[]) => getDetailMock(...args),
  },
}));

vi.mock('react-i18next', () => ({
  initReactI18next: { type: '3rdParty', init: vi.fn() },
  useTranslation: () => ({
    t: (_key: string, opts?: string | Record<string, unknown>) => {
      if (typeof opts === 'string') return opts;
      if (opts && typeof opts.defaultValue === 'string') return opts.defaultValue;
      return _key;
    },
  }),
}));

describe('ImportShareCodeModal', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('auto-previews pasted share code, shows mod metadata and installed status, and installs missing', async () => {
    decodeMock.mockResolvedValueOnce({ v: 1, g: 'hsr', ids: [12345, 67890] });
    getDetailMock
      .mockResolvedValueOnce({
        id: 12345,
        name: 'Kafka Coat Mod',
        author_name: 'CreatorA',
        thumbnail_url: null,
        images: [],
      })
      .mockResolvedValueOnce({
        id: 67890,
        name: 'Firefly Visor',
        author_name: 'CreatorB',
        thumbnail_url: null,
        images: [],
      });
    const onOpenModId = vi.fn();
    const onInstallMissing = vi.fn();
    const onClose = vi.fn();

    render(
      <ImportShareCodeModal
        open
        activeGameId="gimi"
        activeGameType="GIMI"
        knownGbIds={new Set([67890])}
        onInstallMissing={onInstallMissing}
        onClose={onClose}
        onOpenModId={onOpenModId}
      />,
    );

    const textarea = screen.getByPlaceholderText('Paste share code here...');
    fireEvent.paste(textarea, {
      clipboardData: { getData: () => 'EMMM1:test' },
    });

    await waitFor(() => expect(decodeMock).toHaveBeenCalledWith('EMMM1:test'));
    expect(screen.getByRole('status')).toHaveTextContent('hsr');
    expect(await screen.findByText('Kafka Coat Mod')).toBeInTheDocument();
    expect(await screen.findByText('Firefly Visor')).toBeInTheDocument();
    expect(screen.getByText('Installed')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Install Missing (1)' }));
    expect(onInstallMissing).toHaveBeenCalledWith([12345]);
    expect(onClose).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getAllByRole('button', { name: 'View' })[0]);
    expect(onOpenModId).toHaveBeenCalledWith(12345);
  });
});
