import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import type { ReactNode } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { ActiveKeyBinding } from '@/entities/settings';
import { DashboardKeybindingInlineEditor } from './DashboardKeybindingEditDialog';

const mocks = vi.hoisted(() => ({
  readModIniDocuments: vi.fn(),
  mutateAsync: vi.fn(),
  publishQueryInvalidations: vi.fn(),
  toastError: vi.fn(),
}));

vi.mock('@tauri-apps/api/event', () => ({
  emit: vi.fn().mockResolvedValue(undefined),
}));

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    readModIniDocuments: (...args: unknown[]) => mocks.readModIniDocuments(...args),
  },
}));

vi.mock('@/shared/lib/queryRefresh', () => ({
  publishQueryInvalidations: (...args: unknown[]) => mocks.publishQueryInvalidations(...args),
  runtimeQueryKeys: {
    activeKeybindings: ['active-keybindings'],
    previewDetails: ['details'],
  },
}));

vi.mock('@/shared/ui/toast', () => ({
  toast: {
    error: (...args: unknown[]) => mocks.toastError(...args),
    success: vi.fn(),
    warning: vi.fn(),
  },
}));

vi.mock('@/widgets/mod-preview', () => ({
  buildKeyBindSections: () => [
    {
      fileName: 'mod.ini',
      filePath: 'E:/Mods/Amber/SkinA/mod.ini',
      relativePath: 'mod.ini',
      sourceHash: 'hash-1',
      sections: [
        {
          id: 'mod.ini::KeySwap',
          filePath: 'E:/Mods/Amber/SkinA/mod.ini',
          relativePath: 'mod.ini',
          sectionName: 'KeySwap',
          fields: [
            {
              id: 'f-key',
              label: 'key',
              value: 'K',
              lineIndex: 1,
              fileName: 'mod.ini',
              sourceHash: 'hash-1',
            },
          ],
        },
      ],
    },
  ],
  fieldsFromSections: () => [
    {
      id: 'f-key',
      label: 'key',
      value: 'K',
      lineIndex: 1,
      fileName: 'mod.ini',
      sourceHash: 'hash-1',
    },
  ],
  getConflictingKeys: () => new Set<string>(),
  toFieldValueMap: () => ({ 'f-key': 'K' }),
  toIniWritePayload: () => ({
    fieldErrors: {},
    updatesByFile: {
      'E:/Mods/Amber/SkinA/mod.ini': [{ line_index: 1, key: 'key', value: 'J' }],
    },
  }),
  validateKeyBinding: () => null,
  useWriteModIni: () => ({
    mutateAsync: mocks.mutateAsync,
    isPending: false,
  }),
  AdvancedKeybindModal: () => null,
}));

const sampleBinding: ActiveKeyBinding = {
  mod_name: 'Amber Skin',
  folder_path: 'E:/Mods/Amber/SkinA',
  object_type: 'Character',
  matched_alias_name: 'Amber',
  section_name: 'KeySwap',
  key: 'K',
  back: null,
  control_kind: 'key_binding',
  value_summary: null,
};

function renderWithClient(ui: ReactNode) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(<QueryClientProvider client={client}>{ui}</QueryClientProvider>);
}

describe('DashboardKeybindingInlineEditor', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.readModIniDocuments.mockResolvedValue([
      {
        filename: 'mod.ini',
        document: {
          file_name: 'mod.ini',
          file_path: 'E:/Mods/Amber/SkinA/mod.ini',
          relative_path: 'mod.ini',
          content: '[KeySwap]\nkey = K\n',
          source_hash: 'hash-1',
        },
      },
    ]);
    mocks.mutateAsync.mockResolvedValue(undefined);
    mocks.publishQueryInvalidations.mockResolvedValue(undefined);
  });

  it('saves updated keybinding via useWriteModIni and invalidates queries', async () => {
    const onClose = vi.fn();
    renderWithClient(
      <DashboardKeybindingInlineEditor
        gameId="g1"
        keybinding={sampleBinding}
        field="key"
        onClose={onClose}
      />,
    );

    const input = await screen.findByDisplayValue('K');
    fireEvent.change(input, { target: { value: 'J' } });
    fireEvent.click(screen.getAllByRole('button')[1]!);

    await waitFor(() => expect(mocks.mutateAsync).toHaveBeenCalled());
    await waitFor(() => expect(mocks.publishQueryInvalidations).toHaveBeenCalled());
    await waitFor(() => expect(onClose).toHaveBeenCalled());
  });

  it('surfaces write errors without closing the inline editor', async () => {
    mocks.mutateAsync.mockRejectedValueOnce(new Error('disk locked'));
    const onClose = vi.fn();
    renderWithClient(
      <DashboardKeybindingInlineEditor
        gameId="g1"
        keybinding={sampleBinding}
        field="key"
        onClose={onClose}
      />,
    );

    const input = await screen.findByDisplayValue('K');
    fireEvent.change(input, { target: { value: 'J' } });
    fireEvent.click(screen.getAllByRole('button')[1]!);

    await waitFor(() => expect(mocks.mutateAsync).toHaveBeenCalled());
    await waitFor(() => expect(screen.getByRole('alert')).toBeInTheDocument());
    expect(onClose).not.toHaveBeenCalled();
  });
});
