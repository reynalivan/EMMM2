import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '../../../../tests/testing/test-utils';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { KeyViewerRuntimeSection } from './KeyViewerRuntimeSection';

const mockSetRuntimeIncludeEnabled = vi.fn();

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    setRuntimeIncludeEnabled: (...args: unknown[]) => mockSetRuntimeIncludeEnabled(...args),
  },
}));

describe('KeyViewerRuntimeSection', () => {
  beforeEach(() => {
    mockSetRuntimeIncludeEnabled.mockReset();
  });

  it('renders DebuggerActive warning with 1-click Disable Debugger.ini action', async () => {
    mockSetRuntimeIncludeEnabled.mockResolvedValue({
      target: 'debugger_ini',
      enabled: false,
      backup_path: 'E:/GIMI/d3dx.ini.emmm-backup',
      message: 'Debugger.ini disabled',
    });
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    render(
      <QueryClientProvider client={queryClient}>
        <KeyViewerRuntimeSection
          gameId="gimi"
          isLoading={false}
          isError={false}
          runtime={{
            last_sync_unix_ms: 1700000000000,
            publication: 'published',
            reload: 'not_required',
            reload_binding: 'F10',
            cleanup_automatic_disabled: false,
            diagnostics: ['DebuggerActive: Debugger.ini is enabled in importer configuration'],
          }}
        />
      </QueryClientProvider>,
    );

    expect(screen.getByRole('alert')).toHaveTextContent('DebuggerActive:');
    fireEvent.click(screen.getByRole('button', { name: 'Disable Debugger.ini' }));
    await waitFor(() =>
      expect(mockSetRuntimeIncludeEnabled).toHaveBeenCalledWith('gimi', 'debugger_ini', false),
    );
  });
});
