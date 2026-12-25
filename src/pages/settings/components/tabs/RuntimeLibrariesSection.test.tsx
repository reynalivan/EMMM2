import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '../../../../tests/testing/test-utils';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { RuntimeLibrariesSection } from './RuntimeLibrariesSection';

vi.unmock('@tanstack/react-query');

const mockGetStatus = vi.fn();
const mockSetEnabled = vi.fn();
const mockResolveShadow = vi.fn();
const mockInstallManaged = vi.fn();
const mockCheckUpdates = vi.fn();

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    getRuntimeLibraryStatus: (...args: unknown[]) => mockGetStatus(...args),
    setRuntimeIncludeEnabled: (...args: unknown[]) => mockSetEnabled(...args),
    resolveShadowingLibrary: (...args: unknown[]) => mockResolveShadow(...args),
    installManagedRuntimeLibrary: (...args: unknown[]) => mockInstallManaged(...args),
    checkManagedLibraryUpdates: (...args: unknown[]) => mockCheckUpdates(...args),
  },
}));

describe('RuntimeLibrariesSection', () => {
  beforeEach(() => {
    mockGetStatus.mockReset();
    mockSetEnabled.mockReset();
    mockResolveShadow.mockReset();
    mockInstallManaged.mockReset();
    mockCheckUpdates.mockReset();
  });

  it('inspects runtime status, toggles Debugger.ini, and quarantines shadowed Mods copy', async () => {
    mockGetStatus.mockResolvedValue({
      importer_root: 'E:/GIMI',
      d3dx_ini_present: true,
      debugger_active: true,
      debugger_toggle_available: true,
      texfx_present: true,
      texfx_includes_enabled: false,
      libraries: [
        {
          id: 'orfix',
          display_name: 'ORFix',
          source: 'both',
          core_paths: ['Core/GIMI/Libraries/ORFix.ini'],
          mods_paths: ['Libs/ORFix.ini'],
          shadowed_in_mods: true,
          duplicate_in_mods: false,
          copies: [
            {
              location: 'core',
              relative_path: 'Core/GIMI/Libraries/ORFix.ini',
              version: '0.9.22',
              recommended: true,
            },
            {
              location: 'mods',
              relative_path: 'Libs/ORFix.ini',
              version: '0.9.20',
              recommended: false,
            },
          ],
        },
        {
          id: 'texdebugger',
          display_name: 'TextureDebugger',
          source: 'missing',
          core_paths: [],
          mods_paths: [],
          shadowed_in_mods: false,
          duplicate_in_mods: false,
          copies: [],
        },
      ],
      diagnostics: ['DebuggerActive: active'],
    });
    mockSetEnabled.mockResolvedValue({
      target: 'debugger_ini',
      enabled: false,
      backup_path: 'E:/GIMI/d3dx.ini.emmm-backup',
      message: 'Debugger.ini disabled',
    });
    mockResolveShadow.mockResolvedValue({
      disabled_path: 'Libs/DISABLED ORFix.ini',
      original_path: 'Libs/ORFix.ini',
    });
    mockInstallManaged.mockResolvedValue({
      library_id: 'texdebugger',
      target_dir: 'BufferValues',
      installed_files: ['BufferValues/TextureDebugger.ini', 'BufferValues/draw_2d.hlsl'],
      backup_files: [],
    });
    mockCheckUpdates.mockResolvedValue([
      {
        library_id: 'orfix',
        installed_version: '0.9.20',
        upstream_version: '0.9.22',
        update_available: true,
      },
    ]);

    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    render(
      <QueryClientProvider client={queryClient}>
        <RuntimeLibrariesSection gameId="gimi" />
      </QueryClientProvider>,
    );

    // Auto-inspects on mount (no click required).
    await waitFor(() => expect(mockGetStatus).toHaveBeenCalledWith('gimi'));
    expect(await screen.findByRole('heading', { name: 'ORFix' })).toBeInTheDocument();
    expect(screen.getByText('Core + Mods')).toBeInTheDocument();
    expect(screen.getByText('1 Ready')).toBeInTheDocument();
    expect(screen.getByText('1 Issues')).toBeInTheDocument();
    expect(screen.getByText('1 missing')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Disable Debugger.ini' }));
    await waitFor(() => expect(mockSetEnabled).toHaveBeenCalledWith('gimi', 'debugger_ini', false));

    fireEvent.click(screen.getByRole('button', { name: 'Disable copy' }));
    await waitFor(() => expect(mockResolveShadow).toHaveBeenCalledWith('gimi', 'Libs/ORFix.ini'));

    // Core-provided ORFix must not expose Install / Update; select missing TextureDebugger to install.
    expect(screen.queryByRole('button', { name: 'Install / Update' })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /TextureDebugger/ }));
    fireEvent.click(screen.getByRole('button', { name: 'Install to BufferValues' }));
    await waitFor(() => expect(mockInstallManaged).toHaveBeenCalledWith('gimi', 'texdebugger'));

    fireEvent.click(screen.getByRole('button', { name: 'Check Updates' }));
    await waitFor(() => expect(mockCheckUpdates).toHaveBeenCalledWith('gimi'));
    fireEvent.click(screen.getByRole('button', { name: /ORFix/ }));
    expect(await screen.findByText('Update')).toBeInTheDocument();
  });
});
