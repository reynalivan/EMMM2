import { render, screen, waitFor } from '@testing-library/react';
import { useRef } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { BrowserTab } from '@/entities/browser';
import { isDemoMode } from '@/shared/lib/appMode';
import type { BrowserSurfacePresentation } from '../browserSurfacePresentation';
import { useWebviewSync } from './useWebviewSync';

const webview = vi.hoisted(() => ({
  hide: vi.fn().mockResolvedValue(undefined),
  setFocus: vi.fn().mockResolvedValue(undefined),
  setPosition: vi.fn().mockResolvedValue(undefined),
  setSize: vi.fn().mockResolvedValue(undefined),
  show: vi.fn().mockResolvedValue(undefined),
}));

const inactiveWebview = vi.hoisted(() => ({
  hide: vi.fn().mockResolvedValue(undefined),
  setFocus: vi.fn().mockResolvedValue(undefined),
  setPosition: vi.fn().mockResolvedValue(undefined),
  setSize: vi.fn().mockResolvedValue(undefined),
  show: vi.fn().mockResolvedValue(undefined),
}));

const getByLabel = vi.hoisted(() => vi.fn());
const captureTabPreview = vi.hoisted(() => vi.fn().mockResolvedValue('data:image/jpeg;base64,AAA'));

vi.mock('@tauri-apps/api/webview', () => ({
  Webview: { getByLabel },
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    browserCaptureTabPreview: (...args: unknown[]) => captureTabPreview(...args),
  },
}));

vi.mock('@/shared/lib/appMode', () => ({
  isDemoMode: false,
}));

const tab: BrowserTab = {
  id: 'browser-tab-1',
  title: 'Example',
  url: 'https://example.com',
};

const inactiveTab: BrowserTab = {
  id: 'browser-tab-2',
  title: 'Inactive',
  url: 'https://inactive.example.com',
};

function SurfaceHarness({
  presentation,
  tabs = [tab],
  activeTabId = tab.id,
}: {
  presentation: BrowserSurfacePresentation;
  tabs?: BrowserTab[];
  activeTabId?: string;
}) {
  const containerRef = useRef<HTMLDivElement>(null);
  const { snapshotUrl, snapshotTabId } = useWebviewSync(
    containerRef,
    tabs,
    activeTabId,
    presentation,
  );

  return (
    <div ref={containerRef}>
      {snapshotUrl && (
        <img
          data-testid="freeze-snapshot"
          data-tab-id={snapshotTabId ?? ''}
          src={snapshotUrl}
          alt=""
        />
      )}
    </div>
  );
}

function setContainerRect(rect: Partial<DOMRect>) {
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue({
    bottom: (rect.top ?? 0) + (rect.height ?? 0),
    height: rect.height ?? 0,
    left: rect.left ?? 0,
    right: (rect.left ?? 0) + (rect.width ?? 0),
    toJSON: () => ({}),
    top: rect.top ?? 0,
    width: rect.width ?? 0,
    x: rect.left ?? 0,
    y: rect.top ?? 0,
  } as DOMRect);
}

describe('useWebviewSync', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    captureTabPreview.mockResolvedValue('data:image/jpeg;base64,AAA');
    getByLabel.mockImplementation((label: string) =>
      Promise.resolve(label === tab.id ? webview : inactiveWebview),
    );
    setContainerRect({ left: 12, top: 96, width: 800, height: 600 });
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('keeps the webview visible without stealing focus while DOM browser UI is active', async () => {
    expect(isDemoMode).toBe(false);
    render(
      <SurfaceHarness
        presentation={{ visibility: 'visible', focus: 'dom', freezeSurface: false }}
      />,
    );

    await waitFor(() => expect(webview.show).toHaveBeenCalledOnce());

    expect(webview.setSize).toHaveBeenCalledOnce();
    expect(webview.setPosition).toHaveBeenCalledOnce();
    expect(webview.setFocus).not.toHaveBeenCalled();
    expect(webview.hide).not.toHaveBeenCalled();
  });

  it('positions, shows, and focuses only the active webview in normal browser mode', async () => {
    render(
      <SurfaceHarness
        presentation={{ visibility: 'visible', focus: 'browser', freezeSurface: false }}
        tabs={[tab, inactiveTab]}
      />,
    );

    await waitFor(() => expect(webview.setFocus).toHaveBeenCalledOnce());

    expect(webview.setSize).toHaveBeenCalledOnce();
    expect(webview.setPosition).toHaveBeenCalledOnce();
    expect(webview.show).toHaveBeenCalledOnce();
    expect(inactiveWebview.hide).toHaveBeenCalledOnce();
    expect(inactiveWebview.show).not.toHaveBeenCalled();
    expect(inactiveWebview.setFocus).not.toHaveBeenCalled();
  });

  it('captures a freeze-frame snapshot before hiding and clears it after restoring', async () => {
    const { rerender } = render(
      <SurfaceHarness
        presentation={{ visibility: 'visible', focus: 'browser', freezeSurface: false }}
      />,
    );

    await waitFor(() => expect(webview.show).toHaveBeenCalledOnce());

    rerender(
      <SurfaceHarness presentation={{ visibility: 'hidden', focus: 'dom', freezeSurface: true }} />,
    );

    await waitFor(() => expect(webview.hide).toHaveBeenCalledOnce());
    expect(captureTabPreview).toHaveBeenCalledWith(tab.id);
    expect(screen.getByTestId('freeze-snapshot')).toHaveAttribute(
      'src',
      'data:image/jpeg;base64,AAA',
    );

    vi.clearAllMocks();
    rerender(
      <SurfaceHarness
        presentation={{ visibility: 'visible', focus: 'browser', freezeSurface: false }}
      />,
    );

    await waitFor(() => expect(webview.show).toHaveBeenCalledOnce());
    await waitFor(() => expect(screen.queryByTestId('freeze-snapshot')).not.toBeInTheDocument());
  });

  it('restores native content without taking focus when EMMM is in the background', async () => {
    vi.mocked(document.hasFocus).mockReturnValue(false);
    render(
      <SurfaceHarness
        presentation={{ visibility: 'visible', focus: 'browser', freezeSurface: false }}
      />,
    );
    await waitFor(() => expect(webview.show).toHaveBeenCalledOnce());
    expect(webview.setFocus).not.toHaveBeenCalled();
  });

  it('does not take keyboard focus from an existing DOM control after a notice', async () => {
    const { rerender } = render(
      <>
        <input aria-label="Browser address" />
        <SurfaceHarness
          presentation={{ visibility: 'hidden', focus: 'dom', freezeSurface: true }}
        />
      </>,
    );
    await waitFor(() => expect(webview.hide).toHaveBeenCalled());
    const input = document.querySelector('input');
    if (!input) throw new Error('Address control missing');
    input.focus();
    rerender(
      <>
        <input aria-label="Browser address" />
        <SurfaceHarness
          presentation={{ visibility: 'visible', focus: 'browser', freezeSurface: false }}
        />
      </>,
    );
    await waitFor(() => expect(webview.show).toHaveBeenCalled());
    expect(webview.setFocus).not.toHaveBeenCalled();
    expect(input).toHaveFocus();
  });

  it('keeps a live webview mounted when browser chrome takes DOM focus', async () => {
    const { rerender } = render(
      <SurfaceHarness
        presentation={{ visibility: 'visible', focus: 'browser', freezeSurface: false }}
      />,
    );

    await waitFor(() => expect(webview.setFocus).toHaveBeenCalledOnce());

    vi.clearAllMocks();
    rerender(
      <SurfaceHarness
        presentation={{ visibility: 'visible', focus: 'dom', freezeSurface: false }}
      />,
    );

    await waitFor(() => expect(webview.show).toHaveBeenCalledOnce());

    expect(webview.setFocus).not.toHaveBeenCalled();
    expect(webview.hide).not.toHaveBeenCalled();

    vi.clearAllMocks();
    rerender(
      <SurfaceHarness
        presentation={{ visibility: 'visible', focus: 'browser', freezeSurface: false }}
      />,
    );

    await waitFor(() => expect(webview.setFocus).toHaveBeenCalledOnce());

    expect(webview.show).toHaveBeenCalledOnce();
    expect(webview.hide).not.toHaveBeenCalled();
  });

  it('clears the stale snapshot when switching tabs while already frozen', async () => {
    const { rerender } = render(
      <SurfaceHarness
        presentation={{ visibility: 'visible', focus: 'browser', freezeSurface: false }}
        tabs={[tab, inactiveTab]}
        activeTabId={tab.id}
      />,
    );

    await waitFor(() => expect(webview.show).toHaveBeenCalledOnce());

    rerender(
      <SurfaceHarness
        presentation={{ visibility: 'hidden', focus: 'dom', freezeSurface: true }}
        tabs={[tab, inactiveTab]}
        activeTabId={tab.id}
      />,
    );

    await waitFor(() => expect(webview.hide).toHaveBeenCalledOnce());
    expect(screen.getByTestId('freeze-snapshot')).toBeInTheDocument();

    rerender(
      <SurfaceHarness
        presentation={{ visibility: 'hidden', focus: 'dom', freezeSurface: true }}
        tabs={[tab, inactiveTab]}
        activeTabId={inactiveTab.id}
      />,
    );

    await waitFor(() => expect(screen.queryByTestId('freeze-snapshot')).not.toBeInTheDocument());
  });

  it('captures the departing visible tab when right-clicking an inactive tab simultaneously', async () => {
    const { rerender } = render(
      <SurfaceHarness
        presentation={{ visibility: 'visible', focus: 'browser', freezeSurface: false }}
        tabs={[tab, inactiveTab]}
        activeTabId={tab.id}
      />,
    );

    await waitFor(() => expect(webview.show).toHaveBeenCalledOnce());

    rerender(
      <SurfaceHarness
        presentation={{ visibility: 'hidden', focus: 'dom', freezeSurface: true }}
        tabs={[tab, inactiveTab]}
        activeTabId={inactiveTab.id}
      />,
    );

    await waitFor(() => expect(captureTabPreview).toHaveBeenCalledWith(tab.id));
    expect(screen.getByTestId('freeze-snapshot')).toHaveAttribute('data-tab-id', tab.id);
  });

  it('hides native webviews even when the browser container has no dimensions', async () => {
    setContainerRect({ left: 0, top: 0, width: 0, height: 0 });

    render(
      <SurfaceHarness
        presentation={{ visibility: 'hidden', focus: 'dom', freezeSurface: false }}
      />,
    );

    await waitFor(() => expect(webview.hide).toHaveBeenCalledOnce());

    expect(webview.show).not.toHaveBeenCalled();
    expect(webview.setSize).not.toHaveBeenCalled();
    expect(webview.setPosition).not.toHaveBeenCalled();
  });
});
