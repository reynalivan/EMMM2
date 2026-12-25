import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { CustomExternalToolsSection } from './CustomExternalToolsSection';

const saveCustomToolsMock = vi.fn();
const addToastMock = vi.fn();
let currentTools: Array<Record<string, unknown>> = [];

vi.mock('@/shared/api/tauri/bindings', () => ({
  commands: {
    saveCustomTools: (...args: unknown[]) => saveCustomToolsMock(...args),
  },
}));

vi.mock('@/entities/settings', () => ({
  useSettings: () => ({
    settings: {
      external_tools: { custom_tools: currentTools },
    },
  }),
}));

vi.mock('@/shared/ui/toast', () => ({
  useToastStore: (selector: (s: { addToast: typeof addToastMock }) => unknown) =>
    selector({ addToast: addToastMock }),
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

function renderSection() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <CustomExternalToolsSection />
    </QueryClientProvider>,
  );
}

describe('CustomExternalToolsSection', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    currentTools = [];
    saveCustomToolsMock.mockResolvedValue({ external_tools: { custom_tools: [] } });
  });

  it('requires elevated confirmation before saving a run_as_admin tool', async () => {
    renderSection();

    fireEvent.click(screen.getByRole('button', { name: 'Add custom tool' }));
    fireEvent.change(screen.getByPlaceholderText('Tool name (e.g. ORFix)'), {
      target: { value: 'Elevated Tool' },
    });
    fireEvent.change(screen.getByPlaceholderText('Absolute executable path'), {
      target: { value: 'C:\\Tools\\tool.exe' },
    });
    fireEvent.click(screen.getByLabelText('Run as admin'));
    fireEvent.click(screen.getByRole('button', { name: 'Add tool' }));

    expect(saveCustomToolsMock).not.toHaveBeenCalled();
    expect(screen.getByText('Allow elevated execution?')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Trust & Save' }));
    await waitFor(() => expect(saveCustomToolsMock).toHaveBeenCalledTimes(1));
  });

  it('loads an existing tool into the form for editing', async () => {
    currentTools = [
      {
        id: 'tool-1',
        name: 'ORFix',
        executable: 'C:\\Tools\\orfix.exe',
        args: ['{{ModPath}}'],
        working_dir_template: '{{ModsRoot}}',
        scope: 'mod',
        run_as_admin: false,
        auto_reconcile_after_exit: true,
        kill_on_exit: false,
      },
    ];
    renderSection();

    fireEvent.click(screen.getByRole('button', { name: 'Edit tool' }));
    expect(screen.getByDisplayValue('ORFix')).toBeInTheDocument();
    expect(screen.getByDisplayValue('{{ModsRoot}}')).toBeInTheDocument();

    fireEvent.change(screen.getByDisplayValue('ORFix'), { target: { value: 'ORFix v2' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save changes' }));

    await waitFor(() =>
      expect(saveCustomToolsMock).toHaveBeenCalledWith([
        expect.objectContaining({ id: 'tool-1', name: 'ORFix v2' }),
      ]),
    );
  });
});
