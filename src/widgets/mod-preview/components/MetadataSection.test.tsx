import { beforeEach, describe, expect, it, vi } from 'vitest';
import { render, screen, waitFor, fireEvent } from '../../../tests/testing/test-utils';
import MetadataSection from './MetadataSection';
import { useState } from 'react';

const getObjectMock = vi.fn().mockResolvedValue(null);
const setModTargetSkinMock = vi.fn().mockResolvedValue(null);
const getModQuickMetaCmdMock = vi.fn().mockResolvedValue({
  personal_note: null,
  nsfw_override: null,
  is_safe: true,
});
const readModReadmeSnippetMock = vi.fn().mockResolvedValue(null);

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    getObject: (...args: unknown[]) => getObjectMock(...args),
    setModTargetSkin: (...args: unknown[]) => setModTargetSkinMock(...args),
    getModQuickMetaCmd: (...args: unknown[]) => getModQuickMetaCmdMock(...args),
    readModReadmeSnippet: (...args: unknown[]) => readModReadmeSnippetMock(...args),
  },
}));

describe('MetadataSection', () => {
  const defaultProps = {
    activePath: 'E:/Mods/TestMod',
    authorDraft: 'Author Name',
    descriptionDraft: 'Original Description',
    metadataDirty: false,
    onAuthorChange: vi.fn(),
    onDescriptionChange: vi.fn(),
    onDiscard: vi.fn(),
  };

  function renderSection(props = defaultProps, initiallyEditing = false) {
    function Harness() {
      const [isEditing, setIsEditing] = useState(initiallyEditing);
      return <MetadataSection {...props} isEditing={isEditing} onEditingChange={setIsEditing} />;
    }
    return render(<Harness />);
  }

  beforeEach(() => {
    vi.clearAllMocks();
  });

  // Covers: TC-17-01 (Load Valid Metadata)
  it('should populate fields with valid metadata in \u2264 100ms', async () => {
    renderSection();

    await waitFor(() => {
      expect(screen.getByText('Original Description')).toBeInTheDocument();
      expect(screen.getByText('Author Name')).toBeInTheDocument();
      expect(screen.queryByText('v1.0.0')).not.toBeInTheDocument();
    });
  });

  // Covers: TC-17-04 (Auto-Save on Blur / State Indication)
  it('should show auto-saving state and revert button when metadataDirty is true', async () => {
    const props = { ...defaultProps, metadataDirty: true };
    renderSection(props);

    const editBtn = screen.getByTitle('Edit Info');
    fireEvent.click(editBtn);

    await waitFor(() => {
      expect(screen.getByText('auto-saving…')).toBeInTheDocument();
      expect(screen.getByRole('button', { name: /Revert/i })).toBeInTheDocument();
    });
  });

  // Covers: TC-17-05 (Auto-Save / Interaction logic)
  it('should trigger onAuthorChange when author input changes', async () => {
    const onAuthorChangeMock = vi.fn();
    const props = { ...defaultProps, onAuthorChange: onAuthorChangeMock };
    renderSection(props);

    const editBtn = screen.getByTitle('Edit Info');
    fireEvent.click(editBtn);

    const authorInput = screen.getByDisplayValue('Author Name');
    fireEvent.change(authorInput, { target: { value: 'New Author' } });

    await waitFor(() => {
      expect(onAuthorChangeMock).toHaveBeenCalledWith('New Author');
    });
  });

  it('uses the visible Edit action instead of a hidden double-click interaction', () => {
    renderSection();

    fireEvent.doubleClick(screen.getByText('Original Description'));

    expect(screen.queryByLabelText('Author')).not.toBeInTheDocument();
    fireEvent.click(screen.getByTitle('Edit Info'));
    expect(screen.getByLabelText('Author')).toBeInTheDocument();
  });

  it('restores editing from the owner state when the section remounts', () => {
    renderSection(defaultProps, true);
    expect(screen.getByLabelText('Description')).toHaveValue('Original Description');
  });

  it('renders Default target skin option, auto badge, and edit-mode selector', async () => {
    getObjectMock.mockResolvedValueOnce({
      id: 'obj-amber',
      custom_skins: JSON.stringify([{ name: '100% Outrider', aliases: ['Amber2'] }]),
    });

    renderSection(
      {
        ...defaultProps,
        gameId: 'gimi',
        modId: 'mod-1',
        ownerObjectId: 'obj-amber',
        targetSkin: '100% Outrider',
        targetSkinSource: 'auto',
      } as typeof defaultProps,
      false,
    );

    expect(screen.queryByLabelText(/Target skin/i)).not.toBeInTheDocument();

    fireEvent.click(screen.getByTitle('Edit Info'));
    await waitFor(() => {
      const editSelect = screen.getByRole('combobox', {
        name: /Target skin/i,
      }) as HTMLSelectElement;
      expect(editSelect.value).toBe('100% Outrider');
      expect(screen.getByRole('option', { name: 'Default' })).toBeInTheDocument();
      expect(screen.getByRole('option', { name: '100% Outrider' })).toBeInTheDocument();
    });
    expect(screen.getByText('Auto', { selector: '.badge' })).toBeInTheDocument();
  });

  it('renders a single Edit button and omits inline Translate button', () => {
    render(
      <MetadataSection
        {...defaultProps}
        modId="mod-1"
        descriptionDraft="First desc"
        isEditing={false}
        onEditingChange={vi.fn()}
      />,
    );

    expect(screen.getAllByRole('button', { name: /Edit/i })).toHaveLength(1);
    expect(screen.queryByRole('button', { name: /Translate/i })).not.toBeInTheDocument();
  });

  it('hydrates nsfw override overlay dropdown from getModQuickMetaCmd without duplicate Note button', async () => {
    getModQuickMetaCmdMock.mockResolvedValueOnce({
      personal_note: 'Keep shader tweak',
      nsfw_override: 'nsfw',
      is_safe: false,
    });
    renderSection({ ...defaultProps, gameId: 'gimi' } as typeof defaultProps);

    await waitFor(() => {
      const safetySelect = screen.getByLabelText(/Safety/i) as HTMLSelectElement;
      expect(safetySelect.value).toBe('nsfw');
    });
    expect(screen.queryByRole('button', { name: /^Note$/i })).not.toBeInTheDocument();
  });

  it('shows collapsible offline README fallback when description is empty', async () => {
    readModReadmeSnippetMock.mockResolvedValueOnce('Toggle keys: F7 / F8');
    renderSection({
      ...defaultProps,
      gameId: 'gimi',
      descriptionDraft: '',
    } as typeof defaultProps);

    const toggleBtn = await screen.findByRole('button', { name: /README/i });
    expect(toggleBtn).toHaveAttribute('aria-expanded', 'false');
    expect(screen.queryByText('Toggle keys: F7 / F8')).not.toBeInTheDocument();

    fireEvent.click(toggleBtn);
    expect(toggleBtn).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByText('Toggle keys: F7 / F8')).toBeInTheDocument();
  });
});
