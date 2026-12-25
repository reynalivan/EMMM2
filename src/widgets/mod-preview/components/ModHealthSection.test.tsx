import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, within } from '../../../tests/testing/test-utils';
import ModHealthSection, { type ModHealthPanelData } from './ModHealthSection';

const report: ModHealthPanelData = {
  supportLevel: 'experimental',
  issues: [
    {
      severity: 'error',
      code: 'resource_missing',
      message: 'Resource texture.dds is missing.',
      filePath: 'mod.ini',
      line: 12,
    },
    {
      severity: 'warning',
      code: 'orphan_asset',
      message: 'unused.buf is not referenced.',
      filePath: 'unused.buf',
      line: null,
    },
  ],
  assets: {
    referenced: 2,
    inactiveOnly: 1,
    orphan: 1,
    externalReference: 0,
  },
  assetEntries: [
    {
      category: 'referenced',
      relativePath: 'texture.dds',
      sizeBytes: 128,
      sourceFiles: ['mod.ini'],
      assetRole: 'Diffuse',
    },
  ],
  controls: [
    {
      kind: 'key_toggle',
      name: 'Outfit',
      key: '1',
      back: null,
      values: ['0', '1'],
      defaultValue: '0',
    },
  ],
};

describe('ModHealthSection', () => {
  it('shows health counts, support level, and detailed issue tabs', () => {
    const onOpenIssueFile = vi.fn();
    render(
      <ModHealthSection
        report={report}
        isLoading={false}
        onRecheck={vi.fn()}
        onOpenIssueFile={onOpenIssueFile}
      />,
    );

    expect(screen.getByRole('heading', { name: 'Mod Health' })).toBeInTheDocument();
    expect(screen.getByText(/2 issues:/)).toBeInTheDocument();
    expect(screen.getByText('+1 more')).toBeInTheDocument();
    expect(screen.getByText('4 files')).toBeInTheDocument();
    expect(screen.queryByText('Referenced: 2')).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /2 issues:/ }));

    const dialog = screen.getByRole('dialog');
    expect(dialog).toBeInTheDocument();
    expect(within(dialog).getByRole('tab', { name: 'Issues' })).toBeInTheDocument();
    expect(within(dialog).getByText('Resource texture.dds is missing.')).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole('button', { name: 'Open INI' }));
    expect(onOpenIssueFile).toHaveBeenCalledWith('mod.ini');
    fireEvent.click(screen.getByRole('tab', { name: 'Assets' }));
    expect(screen.getAllByText('Referenced')).not.toHaveLength(0);
    expect(screen.getByText('Diffuse')).toBeInTheDocument();
    expect(screen.getByText('Inactive only')).toBeInTheDocument();
    expect(screen.queryByRole('tab', { name: 'Controls' })).not.toBeInTheDocument();
  });

  it('keeps Recheck available when analysis fails', () => {
    const onRecheck = vi.fn();
    render(
      <ModHealthSection
        report={null}
        isLoading={false}
        errorMessage="folder is unavailable"
        onRecheck={onRecheck}
      />,
    );

    expect(
      screen.getByText('Mod Health could not be checked: folder is unavailable'),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Recheck' }));
    expect(onRecheck).toHaveBeenCalledOnce();
  });

  it('shows info hint count instead of no-issues message on info-only reports', () => {
    const infoOnlyReport: ModHealthPanelData = {
      ...report,
      issues: [
        {
          severity: 'info',
          code: 'missing_orfix_hint',
          message: 'Verify ORFix.',
          filePath: 'mod.ini',
          line: 4,
        },
        {
          severity: 'info',
          code: 'deprecated_help_ini',
          message: 'Deprecated help.ini.',
          filePath: 'mod.ini',
          line: 2,
        },
      ],
    };

    render(<ModHealthSection report={infoOnlyReport} isLoading={false} onRecheck={vi.fn()} />);

    expect(screen.getByText(/2 issues:/)).toBeInTheDocument();
    expect(screen.queryByText('No issues found.')).not.toBeInTheDocument();
  });

  it('renders localized badges for library dependency, namespace, and long-path issues', () => {
    const libraryReport: ModHealthPanelData = {
      ...report,
      issues: [
        {
          severity: 'error',
          code: 'missing_library_dependency',
          message: 'Missing ORFix.',
          filePath: 'mod.ini',
          line: 5,
        },
        {
          severity: 'warning',
          code: 'duplicate_library_namespace',
          message: 'Duplicate ORFix library.',
          filePath: 'mod.ini',
          line: null,
        },
        {
          severity: 'warning',
          code: 'duplicate_mod_namespace',
          message: 'Duplicate namespace.',
          filePath: 'mod.ini',
          line: 1,
        },
        {
          severity: 'warning',
          code: 'path_too_long',
          message: 'Path exceeds 200 chars.',
          filePath: 'long/path.dds',
          line: null,
        },
      ],
    };

    render(<ModHealthSection report={libraryReport} isLoading={false} onRecheck={vi.fn()} />);

    fireEvent.click(screen.getByRole('button', { name: /4 issues:/ }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('Missing Library')).toBeInTheDocument();
    expect(within(dialog).getByText('Duplicate Library')).toBeInTheDocument();
    expect(within(dialog).getByText('Duplicate Namespace')).toBeInTheDocument();
    expect(within(dialog).getByText('Path Too Long')).toBeInTheDocument();
  });

  it('renders Overkill signal badge, breakdown tooltip, and Optimize shortcut', () => {
    const overkillReport: ModHealthPanelData = {
      ...report,
      perfProfile: {
        tier: 'overkill',
        estVramBytes: 340 * 1024 * 1024,
        meshBufferBytes: 12 * 1024 * 1024,
        textureCount: 6,
        largeTextureCount: 3,
        missingMipmapCount: 2,
        peakTextureDim: 8192,
        iniHookCount: 18,
        canOptimizeTextures: true,
        recommendedMaxDim: 2048,
        estSavableVramBytes: 220 * 1024 * 1024,
      },
    };

    render(
      <ModHealthSection
        report={overkillReport}
        isLoading={false}
        gameId="gimi"
        folderPath="E:/Mods/Ayaka/Skin"
        onRecheck={vi.fn()}
      />,
    );

    const badge = screen.getByTestId('mod-perf-badge');
    expect(badge).toHaveAttribute('data-perf-tier', 'overkill');
    expect(badge).toHaveTextContent('Overkill');
    expect(badge).toHaveTextContent('~352 MB');
    expect(badge.getAttribute('title')).toContain('8K');
    expect(badge.getAttribute('title')).toContain('220 MB');
    const optimizeBtn = screen.getByRole('button', { name: 'Optimize' });
    expect(optimizeBtn).toBeInTheDocument();
    expect(optimizeBtn).toHaveClass('btn-secondary');
    const filesBtn = screen.getByRole('button', { name: /4 files/ });
    expect(badge.compareDocumentPosition(filesBtn) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it('shows compact translated issue label in the summary row with full message tooltip', () => {
    const duplicateLibReport: ModHealthPanelData = {
      ...report,
      issues: [
        {
          severity: 'warning',
          code: 'duplicate_library_namespace',
          message: 'ORFix library is already active in Core/ and is duplicated in Mods/: ORFix.ini',
          filePath: 'ORFix.ini',
          line: null,
        },
      ],
    };

    render(<ModHealthSection report={duplicateLibReport} isLoading={false} onRecheck={vi.fn()} />);

    const summary = screen.getByText('Duplicate Library');
    expect(summary).toBeInTheDocument();
    expect(summary).toHaveAttribute(
      'title',
      'ORFix library is already active in Core/ and is duplicated in Mods/: ORFix.ini',
    );
    expect(screen.queryByText(/ORFix library is already active in Core\//)).not.toBeInTheDocument();
  });

  it('shows mesh-only hint and hides Optimize button when textures cannot be shrunk', () => {
    const meshHeavyReport: ModHealthPanelData = {
      ...report,
      perfProfile: {
        tier: 'heavy',
        estVramBytes: 8 * 1024 * 1024,
        meshBufferBytes: 60 * 1024 * 1024,
        textureCount: 2,
        largeTextureCount: 0,
        missingMipmapCount: 0,
        peakTextureDim: 1024,
        iniHookCount: 5,
        canOptimizeTextures: false,
        recommendedMaxDim: null,
        estSavableVramBytes: 0,
      },
    };

    render(
      <ModHealthSection
        report={meshHeavyReport}
        isLoading={false}
        gameId="gimi"
        folderPath="E:/Mods/Ayaka/Mesh"
        onRecheck={vi.fn()}
      />,
    );

    expect(screen.getByTestId('mod-perf-badge')).toHaveAttribute('data-perf-tier', 'heavy');
    expect(screen.queryByRole('button', { name: 'Optimize' })).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /4 files/ }));
    fireEvent.click(screen.getByRole('tab', { name: 'Assets' }));
    expect(
      screen.getByText('Heavy mostly due to 3D model detail — cannot be auto-shrunk.'),
    ).toBeInTheDocument();
  });

  it('shows a visible Assets tab when clicking the files card for a referenced-only mod', () => {
    const referencedOnlyReport: ModHealthPanelData = {
      ...report,
      issues: [],
      assets: {
        referenced: 3,
        inactiveOnly: 0,
        orphan: 0,
        externalReference: 0,
      },
      perfProfile: {
        tier: 'light',
        estVramBytes: 4 * 1024 * 1024,
        meshBufferBytes: 1 * 1024 * 1024,
        textureCount: 1,
        largeTextureCount: 0,
        missingMipmapCount: 0,
        peakTextureDim: 1024,
        iniHookCount: 2,
        canOptimizeTextures: false,
        recommendedMaxDim: null,
        estSavableVramBytes: 0,
      },
    };

    render(
      <ModHealthSection report={referencedOnlyReport} isLoading={false} onRecheck={vi.fn()} />,
    );

    fireEvent.click(screen.getByRole('button', { name: /3 files/ }));
    const assetsTab = screen.getByRole('tab', { name: 'Assets' });
    expect(assetsTab).toHaveAttribute('aria-selected', 'true');
    expect(screen.getAllByText('Referenced')).not.toHaveLength(0);
  });

  it('closes the details modal when gameId or folderPath changes', () => {
    const { rerender } = render(
      <ModHealthSection
        report={report}
        isLoading={false}
        gameId="g1"
        folderPath="E:/Mods/A"
        onRecheck={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: /2 issues:/ }));
    expect(screen.getByRole('dialog')).toBeInTheDocument();

    rerender(
      <ModHealthSection
        report={report}
        isLoading={false}
        gameId="g1"
        folderPath="E:/Mods/B"
        onRecheck={vi.fn()}
      />,
    );

    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });
});
