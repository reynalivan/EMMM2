import { act, fireEvent, render, screen, waitFor } from '@/tests/testing/test-utils';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { DownloadConfirmationDialog } from './DownloadConfirmationDialog';
import { BrowserPage } from './BrowserPage';
import { createNewBrowserTab, useBrowserStore } from '@/entities/browser';

const browserPageMocks = vi.hoisted(() => ({
  saveSessionTabs: vi.fn().mockResolvedValue(undefined),
  getSessionTabs: vi.fn().mockResolvedValue([]),
}));

vi.mock('@/shared/api/tauri/bindings', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/shared/api/tauri/bindings')>();
  return {
    ...actual,
    commands: {
      ...actual.commands,
      browserSaveSessionTabs: (...args: unknown[]) => browserPageMocks.saveSessionTabs(...args),
      browserGetSessionTabs: (...args: unknown[]) => browserPageMocks.getSessionTabs(...args),
      browserGetAdblockEnabled: vi.fn().mockResolvedValue(true),
      browserGetHomepage: vi.fn().mockResolvedValue('https://gamebanana.com'),
    },
  };
});

vi.mock('@tauri-apps/api/webview', () => ({
  Webview: { getByLabel: vi.fn().mockResolvedValue(null) },
}));

const browserReturnMocks = vi.hoisted(() => ({
  context: null as {
    view: 'discover';
    reason: 'gb-auth' | 'mod-page';
    tabId: string | null;
  } | null,
  returnFromBrowser: vi.fn(),
  clearBrowserReturnContext: vi.fn(),
}));

vi.mock('@/app/store', () => ({
  useAppStore: (
    selector: (state: {
      activeGameId: string | null;
      browserReturnContext: typeof browserReturnMocks.context;
      returnFromBrowser: typeof browserReturnMocks.returnFromBrowser;
      clearBrowserReturnContext: typeof browserReturnMocks.clearBrowserReturnContext;
    }) => unknown,
  ) =>
    selector({
      activeGameId: 'game-1',
      browserReturnContext: browserReturnMocks.context,
      returnFromBrowser: browserReturnMocks.returnFromBrowser,
      clearBrowserReturnContext: browserReturnMocks.clearBrowserReturnContext,
    }),
}));

vi.mock('@/widgets/top-bar', () => ({
  TopBarActionsPortal: ({ children }: { children: React.ReactNode }) => <div>{children}</div>,
}));

vi.mock('../hooks/useDownloads', () => ({
  useDownloads: () => ({
    downloads: [],
    activeCount: 0,
    cancelDownload: vi.fn(),
    pauseDownload: vi.fn(),
    resumeDownload: vi.fn(),
    retryDownload: vi.fn(),
    deleteDownload: vi.fn(),
    openDownloadFile: vi.fn(),
    openDownloadFolder: vi.fn(),
    importDownload: vi.fn(),
  }),
}));

vi.mock('../hooks/useBrowserLibrary', () => ({
  useBrowserLibrary: () => ({
    bookmarks: [],
    history: [],
    addBookmark: { isPending: false, mutate: vi.fn(), mutateAsync: vi.fn() },
    updateBookmark: { isPending: false, mutate: vi.fn(), mutateAsync: vi.fn() },
    removeBookmark: { isPending: false, mutate: vi.fn(), mutateAsync: vi.fn() },
    clearHistory: { isPending: false, mutate: vi.fn(), mutateAsync: vi.fn() },
  }),
}));

vi.mock('../hooks/useBrowserWebviewEvents', () => ({
  useBrowserWebviewEvents: vi.fn(),
}));

vi.mock('../hooks/useWebviewSync', () => ({
  useWebviewSync: vi.fn().mockReturnValue({ snapshotUrl: null, snapshotTabId: null }),
}));

vi.mock('./BrowserTabBar', () => ({
  BrowserTabBar: () => <div data-testid="browser-tab-bar" />,
}));

vi.mock('./BrowserToolbar', () => ({
  BrowserToolbar: () => <div data-testid="browser-toolbar" />,
}));

vi.mock('./DownloadManagerPanel', () => ({
  DownloadManagerPanel: () => null,
}));

vi.mock('./BrowserLibraryPanel', () => ({
  BrowserLibraryPanel: () => null,
}));

vi.mock('./BrowserNewTabPage', () => ({
  BrowserNewTabPage: () => <div data-testid="browser-new-tab-page" />,
}));

vi.mock('./BrowserChromeTrayPanel', () => ({
  BrowserChromeTrayPanel: () => null,
}));

vi.mock('./BrowserOverlays', () => ({
  BrowserNavigationErrorOverlay: () => null,
  BrowserOverlays: () => null,
}));

describe('DownloadConfirmationDialog', () => {
  it('focuses the download action and rejects the request when Escape is pressed', async () => {
    const onConfirm = vi.fn();
    const onReject = vi.fn();

    render(
      <DownloadConfirmationDialog
        request={{
          id: 'request-1',
          filename: 'mod.zip',
          source_url: 'https://example.com/mod.zip',
          destination_path: 'C:/Downloads/mod.zip',
        }}
        isSubmitting={false}
        onConfirm={onConfirm}
        onReject={onReject}
      />,
    );

    expect(screen.getByRole('dialog')).toBeInTheDocument();
    expect(screen.getByText('mod.zip')).toBeInTheDocument();

    const confirmButton = screen.getByRole('button', { name: 'Download' });
    await waitFor(() => expect(confirmButton).toHaveFocus());

    fireEvent.keyDown(confirmButton, { key: 'Escape', code: 'Escape' });

    expect(onReject).toHaveBeenCalledTimes(1);
    expect(onConfirm).not.toHaveBeenCalled();
  });

  it('does not offer a download action for blocked executable files', async () => {
    const onConfirm = vi.fn();
    const onReject = vi.fn();

    render(
      <DownloadConfirmationDialog
        request={{
          id: 'request-2',
          filename: 'mod-installer.exe',
          source_url: 'https://example.com/mod-installer.exe',
          destination_path: 'C:/Downloads/mod-installer.exe',
          risk_level: 'blocked',
        }}
        isSubmitting={false}
        onConfirm={onConfirm}
        onReject={onReject}
      />,
    );

    expect(
      screen.getByText('Executable and script downloads are blocked to protect your mod library.'),
    ).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Download' })).not.toBeInTheDocument();

    const cancelButton = screen.getByRole('button', { name: 'Cancel' });
    await waitFor(() => expect(cancelButton).toHaveFocus());
    fireEvent.click(cancelButton);

    expect(onReject).toHaveBeenCalledTimes(1);
    expect(onConfirm).not.toHaveBeenCalled();
  });
});

describe('BrowserPage session persistence', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    browserPageMocks.saveSessionTabs.mockClear();
    browserPageMocks.getSessionTabs.mockResolvedValue([]);
    useBrowserStore.setState({
      gameId: 'game-1',
      tabs: [
        {
          ...createNewBrowserTab(),
          id: 'tab-1',
          url: 'https://gamebanana.com',
          title: 'GameBanana',
          isNewTab: false,
          isLoading: false,
        },
      ],
      activeTabId: 'tab-1',
    });
  });

  it('persists an empty array when closing the last non-new tab', async () => {
    render(<BrowserPage />);

    await act(async () => {
      await Promise.resolve();
    });

    act(() => {
      useBrowserStore.setState({ tabs: [], activeTabId: null });
    });

    await act(async () => {
      vi.advanceTimersByTime(600);
      await Promise.resolve();
    });

    expect(browserPageMocks.saveSessionTabs).toHaveBeenCalledWith('game-1', []);
    vi.useRealTimers();
  });

  it('shows Back to Discover banner for gb-auth and returns cleanly', async () => {
    vi.useRealTimers();
    browserReturnMocks.context = { view: 'discover', reason: 'gb-auth', tabId: 'gb-auth-1' };
    browserReturnMocks.returnFromBrowser.mockClear();
    browserReturnMocks.clearBrowserReturnContext.mockClear();
    useBrowserStore.setState({
      gameId: 'game-1',
      tabs: [
        {
          ...createNewBrowserTab(),
          id: 'gb-auth-1',
          url: 'https://gamebanana.com/members/account/login',
          title: 'Sign in',
          isNewTab: false,
          isLoading: false,
        },
      ],
      activeTabId: 'gb-auth-1',
    });

    const { getByRole } = render(<BrowserPage />);
    const backBtn = getByRole('button', { name: 'Back to Discover' });
    backBtn.click();

    expect(browserReturnMocks.returnFromBrowser).toHaveBeenCalledOnce();
    const dismissBtn = getByRole('button', { name: 'Stay in browser' });
    dismissBtn.click();
    expect(browserReturnMocks.clearBrowserReturnContext).toHaveBeenCalledOnce();
    browserReturnMocks.context = null;
  });
});
