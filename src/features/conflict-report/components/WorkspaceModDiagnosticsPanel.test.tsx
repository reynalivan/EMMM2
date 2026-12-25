import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '../../../tests/testing/test-utils';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { WorkspaceModDiagnosticsPanel } from './WorkspaceModDiagnosticsPanel';

const mockResolveShadow = vi.fn();

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    resolveShadowingLibrary: (...args: unknown[]) => mockResolveShadow(...args),
    auditGameModDiagnostics: vi.fn(),
  },
}));

describe('WorkspaceModDiagnosticsPanel', () => {
  beforeEach(() => {
    mockResolveShadow.mockReset();
  });

  it('shows 1-click Disable copy button for Core-shadowed library issues', async () => {
    mockResolveShadow.mockResolvedValue({
      disabled_path: 'Libs/DISABLED ORFix.ini',
      original_path: 'Libs/ORFix.ini',
    });
    const refetch = vi.fn().mockResolvedValue(undefined);
    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });

    render(
      <QueryClientProvider client={queryClient}>
        <WorkspaceModDiagnosticsPanel
          gameId="gimi"
          query={
            {
              data: {
                scanned_ini_count: 5,
                issues: [
                  {
                    severity: 'warning',
                    code: 'duplicate_library_namespace',
                    message:
                      'ORFix library is already active in Core/ and is duplicated in Mods/: Core/GIMI/Libraries/ORFix.ini, Libs/ORFix.ini',
                    file_path: 'Libs/ORFix.ini',
                    section: null,
                    line: null,
                  },
                ],
              },
              isError: false,
              refetch,
            } as never
          }
        />
      </QueryClientProvider>,
    );

    fireEvent.click(screen.getByRole('button', { name: 'Disable copy' }));
    await waitFor(() => expect(mockResolveShadow).toHaveBeenCalledWith('gimi', 'Libs/ORFix.ini'));
    expect(refetch).toHaveBeenCalled();
  });
});
