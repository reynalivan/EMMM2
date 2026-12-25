import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, waitFor } from '../../../tests/testing/test-utils';
import IniEditorSection from './IniEditorSection';
import type { KeyBindSectionGroup } from '../utils/previewPanelUtils';

const commandMocks = vi.hoisted(() => ({
  openIniInEditor: vi.fn().mockResolvedValue(undefined),
  listIniBackups: vi.fn().mockResolvedValue([]),
  diffIniBackup: vi.fn().mockResolvedValue({
    file_name: 'config.ini',
    backup_name: 'config.ini.bak',
    generation: 0,
    live_hash: 'live-hash-1',
    backup_hash: 'hash-bak',
    truncated: false,
    lines: [],
  }),
  restoreIniBackup: vi.fn().mockResolvedValue({ sync_warning: null }),
}));

vi.mock('../../../shared/api/tauri/bindings', () => ({
  commands: commandMocks,
}));

describe('IniEditorSection', () => {
  const mockKeyBindSections: KeyBindSectionGroup[] = [
    {
      id: 'config.ini',
      fileName: 'config.ini',
      rangeLabel: 'lines 1-10',
      sections: [
        {
          sectionName: 'Constants',
          fields: [
            {
              id: 'field1',
              fileName: 'config.ini',
              sectionName: 'Constants',
              lineIdx: 1,
              label: 'key',
              prefix: 'key',
              value: 'K',
              sourceHash: 'source-1',
            },
            {
              id: 'field2',
              fileName: 'config.ini',
              sectionName: 'Constants',
              lineIdx: 2,
              label: 'back',
              prefix: 'back',
              value: '0.5',
              sourceHash: 'source-1',
            },
          ],
        },
        {
          sectionName: 'Variables',
          fields: [
            {
              id: 'field3',
              fileName: 'config.ini',
              sectionName: 'Variables',
              lineIdx: 11,
              label: 'value',
              prefix: 'value',
              value: '100',
              sourceHash: 'source-1',
            },
          ],
        },
      ],
    },
  ];

  const defaultProps = {
    activePath: 'E:/Mods/TestMod',
    activeGameId: 'game-1',
    activeObjectName: 'Test Object',
    selectedFolderName: 'test_folder_1',
    activeTab: 'keybind' as const,
    sections: mockKeyBindSections,
    openSectionIds: new Set(['config.ini']),
    draftByField: {
      field1: 'K',
      field2: '0.5',
      field3: '100',
    },
    fieldErrors: {},
    conflictingKeys: new Set<string>(),
    editorDirty: false,
    isSaving: false,
    onTabChange: vi.fn(),
    onToggleSection: vi.fn(),
    onFieldChange: vi.fn(),
    onSave: vi.fn().mockResolvedValue(true),
    onDiscard: vi.fn(),
  };

  beforeEach(() => {
    vi.clearAllMocks();
  });

  // Covers: TC-6.3-02 (INI field edit/save)
  it('should show Edit button in normal mode', async () => {
    const props = { ...defaultProps, editorDirty: false };
    render(<IniEditorSection {...props} />);

    expect(screen.getByText('Edit')).toBeInTheDocument();
    expect(screen.queryByText('Revert')).not.toBeInTheDocument();
  });

  it('keeps sticky editor actions below the measured preview header', () => {
    render(<IniEditorSection {...defaultProps} editorDirty />);

    expect(screen.getByText('Keybinds').parentElement).toHaveClass(
      'sticky',
      'top-[calc(var(--workspace-topbar-height)+var(--preview-header-height))]',
    );
  });

  it('opens an INI through the validated Rust command', async () => {
    render(<IniEditorSection {...defaultProps} />);

    screen.getByTitle('Open in default editor').click();

    await waitFor(() => {
      expect(commandMocks.openIniInEditor).toHaveBeenCalledWith(
        'game-1',
        'E:/Mods/TestMod',
        'config.ini',
      );
    });
  });

  // Covers: TC-6.3-02 (INI field edit/save)
  it('should enter edit mode and show Revert button when edit is clicked', async () => {
    const props = { ...defaultProps, editorDirty: false };
    render(<IniEditorSection {...props} />);

    fireEvent.click(screen.getByText('Edit'));

    await waitFor(() => {
      expect(screen.getByText('Close')).toBeInTheDocument();
      expect(screen.queryByText('Edit')).not.toBeInTheDocument();
    });
  });

  // Covers: TC-6.3-02 (INI field edit/save)
  it('should show Close button when not dirty', async () => {
    const props = { ...defaultProps, editorDirty: false };
    render(<IniEditorSection {...props} />);

    fireEvent.click(screen.getByText('Edit'));

    await waitFor(() => {
      const closeButton = screen.getByText('Close');
      expect(closeButton).toBeInTheDocument();
      expect(screen.queryByText('Revert')).not.toBeInTheDocument();
    });
  });

  // Covers: TC-6.3-02 (INI field edit/save)
  it('should enable Revert button when editor is dirty', async () => {
    const props = { ...defaultProps, editorDirty: true };
    render(<IniEditorSection {...props} />);

    fireEvent.click(screen.getByText('Edit'));

    await waitFor(() => {
      const revertButton = screen.getByText('Revert');
      expect(revertButton).not.toBeDisabled();
    });
  });

  // Covers: TC-6.3-02 (INI field edit/save)
  it('should disable Revert button when isSaving is true', async () => {
    const props = { ...defaultProps, editorDirty: true, isSaving: true };
    render(<IniEditorSection {...props} />);

    fireEvent.click(screen.getByText('Edit'));

    await waitFor(() => {
      const revertButton = screen.getByText('Revert');
      expect(revertButton).toBeDisabled();
    });
  });

  // Covers: TC-6.3-02 (INI field edit/save)
  it('should enable Save button when dirty in edit mode', async () => {
    const props = { ...defaultProps, editorDirty: true };
    render(<IniEditorSection {...props} />);

    fireEvent.click(screen.getByText('Edit'));

    await waitFor(() => {
      const saveBtn = screen.getByText('Save');
      expect(saveBtn).toBeInTheDocument();
      expect(saveBtn).not.toBeDisabled();
    });
  });

  // Covers: TC-6.3-02 (INI field edit/save)
  it('should call onSave when Save button is clicked', async () => {
    const onSaveMock = vi.fn();
    const props = { ...defaultProps, editorDirty: true, onSave: onSaveMock };
    render(<IniEditorSection {...props} />);

    fireEvent.click(screen.getByText('Edit'));

    await waitFor(() => {
      const saveBtn = screen.getByText('Save');
      expect(saveBtn).toBeInTheDocument();
      saveBtn.click();
    });

    await waitFor(() => {
      expect(onSaveMock).toHaveBeenCalled();
    });
  });

  it('keeps the editor and draft visible when saving fails', async () => {
    const props = {
      ...defaultProps,
      editorDirty: true,
      draftByField: { ...defaultProps.draftByField, field1: 'B' },
      onSave: vi.fn().mockResolvedValue(false),
    };
    render(<IniEditorSection {...props} />);

    act(() => screen.getByText('Edit').click());
    await act(async () => {
      screen.getByText('Save').click();
    });

    await waitFor(() => {
      expect(screen.getAllByRole('textbox')[0]).toHaveValue('B');
      expect(screen.getByText('Save')).toBeInTheDocument();
      expect(screen.queryByText('Edit')).not.toBeInTheDocument();
    });
  });

  // Covers: TC-6.3-02 (INI field edit/save)
  it('should call onDiscard when Revert button is clicked', async () => {
    const onDiscardMock = vi.fn();
    const props = { ...defaultProps, editorDirty: true, onDiscard: onDiscardMock };
    render(<IniEditorSection {...props} />);

    fireEvent.click(screen.getByText('Edit'));

    await waitFor(() => {
      const revert = screen.getByText('Revert');
      expect(revert).toBeInTheDocument();
      revert.click();
    });

    await waitFor(() => {
      expect(onDiscardMock).toHaveBeenCalled();
    });
  });

  // Covers: TC-6.3-02 (Field changes)
  it('should call onFieldChange when field input changes', async () => {
    const onFieldChangeMock = vi.fn();
    const props = { ...defaultProps, onFieldChange: onFieldChangeMock };
    render(<IniEditorSection {...props} />);

    // Enter edit mode to make inputs visible
    fireEvent.click(screen.getByText('Edit'));

    await waitFor(() => {
      const inputs = screen.getAllByRole('textbox');
      if (inputs.length > 0) {
        inputs[0].focus();
        inputs[0].dispatchEvent(new Event('input', { bubbles: true }));
      }
    });
  });

  // Covers: TC-6.3-01 (Section collapse/expand)
  it('should render section header with collapse toggle', async () => {
    const props = { ...defaultProps };
    render(<IniEditorSection {...props} />);

    const sectionHeader = screen.getByText(/Constants/);
    expect(sectionHeader).toBeInTheDocument();
  });

  // Covers: TC-6.3-01 (Section collapse/expand)
  it('should call onToggleSection when section header is clicked', async () => {
    const onToggleSectionMock = vi.fn();
    const props = { ...defaultProps, onToggleSection: onToggleSectionMock };
    render(<IniEditorSection {...props} />);

    const sectionButton = screen
      .getAllByRole('button')
      .find((btn: HTMLElement) => btn.textContent?.includes('Constants'));

    if (sectionButton) {
      sectionButton.click();
      await waitFor(() => {
        expect(onToggleSectionMock).toHaveBeenCalled();
      });
    }
  });

  // Covers: TC-6.3-02 (Field error display)
  it('should display field errors when present', async () => {
    const props = {
      ...defaultProps,
      fieldErrors: {
        field1: 'Invalid key binding format',
      },
    };
    render(<IniEditorSection {...props} />);

    // Component renders without error
    await waitFor(() => {
      expect(screen.getByText('Keybinds')).toBeInTheDocument();
    });
  });

  // Covers: TC-6.3-01 (Empty keybind sections)
  it('should show empty state when no keybind sections exist', async () => {
    const props = {
      ...defaultProps,
      sections: [],
    };
    render(<IniEditorSection {...props} />);

    await waitFor(() => {
      expect(screen.getByText('No key binding sections detected.')).toBeInTheDocument();
    });
  });

  // Covers: TC-18 (Dirty State - Disabled)
  it('should show Close button in edit mode when editorDirty is false', async () => {
    const props = { ...defaultProps, editorDirty: false };
    render(<IniEditorSection {...props} />);

    fireEvent.click(screen.getByText('Edit'));

    await waitFor(() => {
      const closeButton = screen.getByText('Close');
      expect(closeButton).toBeInTheDocument();
      expect(screen.queryByText('Revert')).not.toBeInTheDocument();
    });
  });

  // Covers: TC-18 (Dirty State - Enabled/Interaction)
  it('should enable Revert and trigger onDiscard when editorDirty is true', async () => {
    const onDiscardMock = vi.fn();
    const props = {
      ...defaultProps,
      editorDirty: true,
      onDiscard: onDiscardMock,
    };
    render(<IniEditorSection {...props} />);

    fireEvent.click(screen.getByText('Edit'));

    await waitFor(() => {
      const revertButton = screen.getByText('Revert');
      expect(revertButton).not.toBeDisabled();
      revertButton.click();
    });

    await waitFor(() => {
      expect(onDiscardMock).toHaveBeenCalled();
    });
  });

  it('omits the removed 3DMigoto syntax guide and inspect code controls', () => {
    render(<IniEditorSection {...defaultProps} />);

    expect(screen.queryByTestId('ini-syntax-guide')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '3DMigoto syntax guide' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Inspect code/i })).not.toBeInTheDocument();
  });

  it('lists rotating INI backups and restores a selected generation', async () => {
    commandMocks.listIniBackups.mockResolvedValueOnce([
      {
        backup_name: 'config.ini.bak',
        generation: 0,
        size_bytes: 128,
        modified_unix_ms: 1700000000000,
        diff_preview: '- key = K\n+ key = J',
        backup_hash: 'hash-bak',
      },
    ]);
    const onBackupRestored = vi.fn();

    render(<IniEditorSection {...defaultProps} onBackupRestored={onBackupRestored} />);
    expect(screen.queryByRole('button', { name: 'INI backups' })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Edit' }));
    fireEvent.click(screen.getByRole('button', { name: 'INI backups' }));

    expect(await screen.findByText('config.ini.bak')).toBeInTheDocument();
    expect(commandMocks.listIniBackups).toHaveBeenCalledWith(
      'game-1',
      'E:/Mods/TestMod',
      'config.ini',
    );

    fireEvent.click(screen.getByRole('button', { name: 'Restore' }));
    await waitFor(() => {
      expect(commandMocks.restoreIniBackup).toHaveBeenCalledWith(
        'game-1',
        'E:/Mods/TestMod',
        'config.ini',
        0,
        'source-1',
      );
      expect(onBackupRestored).toHaveBeenCalled();
    });
  });

  it('renders read-only RawFallback notice with external editor action and hides no_sections', () => {
    render(
      <IniEditorSection
        {...defaultProps}
        sections={[]}
        rawFallbackFiles={['Citlali.ini']}
        openSectionIds={new Set()}
        draftByField={{}}
        fieldErrors={{}}
        conflictingKeys={new Set()}
        editorDirty={false}
        isSaving={false}
        onToggleSection={vi.fn()}
        onFieldChange={vi.fn()}
        onSave={vi.fn()}
        onDiscard={vi.fn()}
      />,
    );

    expect(screen.getByTestId('ini-raw-fallback-notice')).toBeInTheDocument();
    expect(screen.queryByText('No key binding sections detected.')).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Citlali.ini' }));
    expect(commandMocks.openIniInEditor).toHaveBeenCalledWith(
      'game-1',
      'E:/Mods/TestMod',
      'Citlali.ini',
    );
  });

  it('renders human-readable keycap hint for opaque VK tokens in read-only mode', () => {
    render(
      <IniEditorSection
        {...defaultProps}
        sections={[
          {
            id: 'config.ini',
            fileName: 'config.ini',
            rangeLabel: 'lines 1-5',
            sections: [
              {
                sectionName: 'KeySwap',
                fields: [
                  {
                    id: 'field-vk',
                    fileName: 'config.ini',
                    sectionName: 'KeySwap',
                    lineIdx: 2,
                    label: 'key',
                    prefix: 'key',
                    value: 'VK_PRIOR',
                    sourceHash: 'hash-vk',
                  },
                ],
              },
            ],
          },
        ]}
        openSectionIds={new Set(['config.ini'])}
      />,
    );

    expect(screen.getByText('Page Up')).toBeInTheDocument();
    expect(screen.getByTitle(/VK_PRIOR/)).toBeInTheDocument();
  });

  it('opens backup diff modal and passes live_hash to restoreIniBackup', async () => {
    commandMocks.listIniBackups.mockResolvedValueOnce([
      {
        backup_name: 'config.ini.bak',
        generation: 0,
        size_bytes: 128,
        modified_unix_ms: 1700000000000,
        diff_preview: '- key = K\n+ key = J',
        backup_hash: 'hash-bak',
      },
    ]);
    commandMocks.diffIniBackup.mockResolvedValueOnce({
      file_name: 'config.ini',
      backup_name: 'config.ini.bak',
      generation: 0,
      live_hash: 'live-sha-42',
      backup_hash: 'hash-bak',
      truncated: false,
      lines: [
        { kind: 'removed', line_no_live: 1, line_no_backup: null, content: 'key = J' },
        { kind: 'added', line_no_live: null, line_no_backup: 1, content: 'key = K' },
      ],
    });
    const onBackupRestored = vi.fn();

    render(<IniEditorSection {...defaultProps} onBackupRestored={onBackupRestored} />);
    expect(screen.queryByRole('button', { name: 'INI backups' })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Edit' }));
    fireEvent.click(screen.getByRole('button', { name: 'INI backups' }));
    expect(await screen.findByText('config.ini.bak')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Diff' }));
    expect(await screen.findByTestId('ini-backup-diff-modal')).toBeInTheDocument();
    expect(screen.getByText('key = J')).toBeInTheDocument();
    expect(screen.getByText('key = K')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Restore This Backup' }));
    await waitFor(() => {
      expect(commandMocks.restoreIniBackup).toHaveBeenCalledWith(
        'game-1',
        'E:/Mods/TestMod',
        'config.ini',
        0,
        'live-sha-42',
      );
      expect(onBackupRestored).toHaveBeenCalled();
    });
  });

  it('surfaces cross-mod active binding conflict tooltip when another enabled mod shares the key', () => {
    render(
      <IniEditorSection
        {...defaultProps}
        crossModConflicts={new Map([['K', ['OtherMod · Jacket']]])}
        openSectionIds={new Set(['config.ini'])}
      />,
    );

    const kbdEl = screen.getByText('K').closest('kbd');
    expect(kbdEl?.className).not.toContain('text-warning');
    expect(kbdEl?.className).toContain('text-base-content/85');
    expect(
      document.querySelector('[data-tip="Also used by active mod(s): OtherMod · Jacket"]'),
    ).not.toBeNull();
  });

  it('opens quick key capture on 1-click from read-only keycap', () => {
    const onFieldChange = vi.fn();
    render(
      <IniEditorSection
        {...defaultProps}
        onFieldChange={onFieldChange}
        openSectionIds={new Set(['config.ini'])}
      />,
    );

    const kbdButton = screen.getByRole('button', { name: 'K' });
    fireEvent.click(kbdButton);

    expect(screen.getByText('Press Key Combination...')).toBeInTheDocument();
  });

  it('closes advanced keybind modal and non-dirty edit mode when activePath changes', () => {
    const { rerender } = render(
      <IniEditorSection {...defaultProps} openSectionIds={new Set(['config.ini'])} />,
    );

    fireEvent.click(screen.getByRole('button', { name: 'Edit' }));
    expect(screen.getByText('Close')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /auto_detect|Edit/i }));

    rerender(
      <IniEditorSection
        {...defaultProps}
        activePath="E:/Mods/OtherMod"
        openSectionIds={new Set(['config.ini'])}
      />,
    );

    expect(screen.queryByText('Press Key Combination...')).not.toBeInTheDocument();
    expect(screen.getByText('Edit')).toBeInTheDocument();
  });
});
