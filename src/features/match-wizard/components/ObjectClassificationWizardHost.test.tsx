import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { Fragment, type ReactNode } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type {
  CanonicalClassificationCatalogEntry,
  ObjectClassificationPreviewItem,
} from '../../../shared/api/tauri/bindings.gen';
import { openObjectClassificationWizard } from '@/features/import-batches/@x/match-wizard';
import { ObjectClassificationWizardHost } from './ObjectClassificationWizardHost';

const mocks = vi.hoisted(() => ({
  applyObjectClassificationBatch: vi.fn(),
  getGames: vi.fn(),
  listCanonicalClassificationCatalog: vi.fn(),
  toastError: vi.fn(),
  toastSuccess: vi.fn(),
  publishQueryScopes: vi.fn(),
}));

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, values?: { count?: number; name?: string; mods?: number }) => {
      if (values?.count !== undefined) return `${key}:${values.count}`;
      if (values?.name !== undefined) return `${key}:${values.name}`;
      return key;
    },
  }),
  initReactI18next: { type: '3rdParty', init: vi.fn() },
}));
vi.mock('../../../shared/api/tauri/bindings', () => ({
  commands: {
    applyObjectClassificationBatch: mocks.applyObjectClassificationBatch,
    getGames: mocks.getGames,
    listCanonicalClassificationCatalog: mocks.listCanonicalClassificationCatalog,
  },
}));
vi.mock('@/shared/ui/toast', () => ({
  toast: { error: mocks.toastError, success: mocks.toastSuccess, warning: vi.fn() },
}));
vi.mock('@/shared/ui/liquid', () => ({
  LiquidSurface: ({ children }: { children: ReactNode }) => <div>{children}</div>,
}));
vi.mock('@/shared/lib/queryRefresh', () => ({ publishQueryScopes: mocks.publishQueryScopes }));
vi.mock('@/shared/ui/components/ui/VirtualList', () => ({
  default: ({
    items,
    getItemKey,
    renderItem,
  }: {
    items: unknown[];
    getItemKey: (item: unknown) => string;
    renderItem: (item: unknown) => ReactNode;
  }) => (
    <div>
      {items.map((item) => (
        <Fragment key={getItemKey(item)}>{renderItem(item)}</Fragment>
      ))}
    </div>
  ),
}));

const ayaka: CanonicalClassificationCatalogEntry = {
  entryKey: 'ayaka',
  name: 'Ayaka',
  category: 'Character',
  metadata: { element: 'Cryo', rarity: '5-Star' },
  thumbnailPath: null,
  aliases: ['Kamisato Ayaka'],
};

const raiden: CanonicalClassificationCatalogEntry = {
  entryKey: 'raiden-shogun',
  name: 'Raiden Shogun',
  category: 'Character',
  metadata: { element: 'Electro', rarity: '5-Star' },
  thumbnailPath: null,
  aliases: ['Raiden'],
};

function previewItem(
  objectId: string,
  objectName: string,
  suggestion: ObjectClassificationPreviewItem['canonicalSuggestions'][number] | null,
): ObjectClassificationPreviewItem {
  return {
    objectId,
    objectName,
    sourcePath: `C:/Mods/${objectName}`,
    currentCategory: 'Other',
    canonicalSuggestions: suggestion ? [suggestion] : [],
    fingerprint: {
      path: `C:/Mods/${objectName}`,
      modifiedUnixMs: '1',
      sizeBytes: '1',
      fileCount: 1,
    },
  };
}

function renderHost() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <ObjectClassificationWizardHost />
    </QueryClientProvider>,
  );
}

async function openWizard(items: ObjectClassificationPreviewItem[]) {
  act(() =>
    openObjectClassificationWizard({
      gameId: 'game-1',
      objectIds: items.map((item) => item.objectId),
      initialItems: items,
    }),
  );
  await screen.findByRole('dialog', { name: 'classification_title' });
}

describe('ObjectClassificationWizardHost', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.getGames.mockResolvedValue([]);
    mocks.listCanonicalClassificationCatalog.mockResolvedValue([ayaka, raiden]);
    mocks.applyObjectClassificationBatch.mockResolvedValue({
      applied: 1,
      childModsUpdated: 0,
      aliasesChanged: false,
      disabledObjects: 0,
      disableWarning: null,
    });
    mocks.publishQueryScopes.mockResolvedValue(undefined);
  });

  it('bulk-selects only AutoMatched high-confidence recommendations and applies selected rows', async () => {
    renderHost();
    await openWizard([
      previewItem('object-ayaka', 'Ayaka source', {
        entryKey: 'ayaka',
        name: 'Ayaka',
        matchedAlias: null,
        confidencePercentage: 91,
        confidenceTier: 'high',
        matchStatus: 'auto_matched',
        evidence: [],
      }),
      previewItem('object-raiden', 'Raiden source', {
        entryKey: 'raiden-shogun',
        name: 'Raiden Shogun',
        matchedAlias: 'Raiden',
        confidencePercentage: 93,
        confidenceTier: 'high',
        matchStatus: 'needs_review',
        evidence: [],
      }),
    ]);

    fireEvent.click(screen.getByRole('button', { name: 'classification_select_high_confidence' }));

    expect(screen.getByLabelText('classification_select_row:Ayaka source')).toBeChecked();
    expect(screen.getByLabelText('classification_select_row:Raiden source')).not.toBeChecked();

    fireEvent.click(screen.getByRole('button', { name: 'classification_apply_selected:1' }));

    await waitFor(() =>
      expect(mocks.applyObjectClassificationBatch).toHaveBeenCalledWith({
        gameId: 'game-1',
        disableAfterApply: false,
        items: [
          {
            objectId: 'object-ayaka',
            decision: { kind: 'canonical', entryKey: 'ayaka' },
            fingerprint: expect.any(Object),
          },
        ],
      }),
    );
    expect(mocks.publishQueryScopes).toHaveBeenCalledWith(expect.anything(), [
      'workspaceViewModel',
      'objectRows',
      'objectCounts',
      'folderMetadata',
      'dashboard',
    ]);
  });

  it('uses manual classification only after the fallback is chosen', async () => {
    renderHost();
    await openWizard([previewItem('object-unknown', 'Unknown source', null)]);

    const catalogSearch = screen.getByRole('combobox', {
      name: 'classification_catalog_search_label',
    });
    fireEvent.focus(catalogSearch);
    fireEvent.click(screen.getByRole('option', { name: /classification_manual/ }));
    expect(screen.getByText('classification_footer_pending')).toBeInTheDocument();
    fireEvent.click(screen.getByLabelText('classification_select_row:Unknown source'));
    expect(screen.getByText('classification_footer_ready:1')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'classification_apply_selected:1' }));

    await waitFor(() =>
      expect(mocks.applyObjectClassificationBatch).toHaveBeenCalledWith(
        expect.objectContaining({
          items: [
            expect.objectContaining({
              decision: { kind: 'manual', category: 'Other', subCategory: null, metadata: {} },
            }),
          ],
        }),
      ),
    );
  });

  it('keeps the newest launch when earlier catalog requests finish later', async () => {
    renderHost();
    const resolvers: Array<(entries: CanonicalClassificationCatalogEntry[]) => void> = [];
    mocks.listCanonicalClassificationCatalog.mockImplementation(
      () =>
        new Promise((resolve) => {
          resolvers.push(resolve);
        }),
    );
    const firstItem = previewItem('object-first', 'First launch', null);
    const secondItem = previewItem('object-second', 'Second launch', null);
    act(() => {
      openObjectClassificationWizard({
        gameId: 'game-1',
        objectIds: [],
        initialItems: [firstItem],
      });
      openObjectClassificationWizard({
        gameId: 'game-2',
        objectIds: [],
        initialItems: [secondItem],
      });
    });

    await act(async () => resolvers[1]([raiden]));
    expect(await screen.findByText('Second launch')).toBeInTheDocument();
    await act(async () => resolvers[0]([ayaka]));

    expect(screen.getByText('Second launch')).toBeInTheDocument();
    expect(screen.queryByText('First launch')).not.toBeInTheDocument();
  });

  it('ignores errors from a superseded launch', async () => {
    renderHost();
    const resolvers: Array<{
      resolve: (entries: CanonicalClassificationCatalogEntry[]) => void;
      reject: (error: Error) => void;
    }> = [];
    mocks.listCanonicalClassificationCatalog.mockImplementation(
      () => new Promise((resolve, reject) => resolvers.push({ resolve, reject })),
    );
    const firstComplete = vi.fn();
    act(() => {
      openObjectClassificationWizard({
        gameId: 'game-1',
        objectIds: [],
        initialItems: [previewItem('object-old', 'Old launch', null)],
        onComplete: firstComplete,
      });
      openObjectClassificationWizard({
        gameId: 'game-2',
        objectIds: [],
        initialItems: [previewItem('object-current', 'Current launch', null)],
      });
    });

    await act(async () => resolvers[1].resolve([raiden]));
    expect(await screen.findByText('Current launch')).toBeInTheDocument();
    await act(async () => resolvers[0].reject(new Error('stale failure')));

    expect(screen.getByText('Current launch')).toBeInTheDocument();
    expect(mocks.toastError).not.toHaveBeenCalled();
    expect(firstComplete).toHaveBeenCalledWith('cancelled');
  });

  it('cancels incoming launches during apply and preserves the applied callback', async () => {
    renderHost();
    let resolveApply!: (result: {
      applied: number;
      childModsUpdated: number;
      aliasesChanged: boolean;
      disabledObjects: number;
      disableWarning: null;
    }) => void;
    mocks.applyObjectClassificationBatch.mockReturnValue(
      new Promise((resolve) => {
        resolveApply = resolve;
      }),
    );
    const firstComplete = vi.fn();
    const firstItem = previewItem('object-first', 'First launch', null);
    act(() =>
      openObjectClassificationWizard({
        gameId: 'game-1',
        objectIds: [],
        initialItems: [firstItem],
        onComplete: firstComplete,
      }),
    );
    await screen.findByText('First launch');
    fireEvent.focus(screen.getByRole('combobox', { name: 'classification_catalog_search_label' }));
    fireEvent.click(screen.getByRole('option', { name: /classification_manual/ }));
    fireEvent.click(screen.getByLabelText('classification_select_row:First launch'));
    fireEvent.click(screen.getByRole('button', { name: 'classification_apply_selected:1' }));

    const secondComplete = vi.fn();
    act(() =>
      openObjectClassificationWizard({
        gameId: 'game-2',
        objectIds: [],
        initialItems: [previewItem('object-current', 'Current launch', null)],
        onComplete: secondComplete,
      }),
    );
    const cancelButton = screen.getByRole('button', { name: 'common:actions.cancel' });
    expect(cancelButton).toBeDisabled();
    expect(secondComplete).toHaveBeenCalledWith('cancelled');

    await act(async () =>
      resolveApply({
        applied: 1,
        childModsUpdated: 0,
        aliasesChanged: false,
        disabledObjects: 0,
        disableWarning: null,
      }),
    );

    expect(firstComplete).toHaveBeenCalledWith('applied');
    expect(screen.queryByRole('dialog', { name: 'classification_title' })).not.toBeInTheDocument();
  });

  it('does not clear the newer launch busy state when an earlier ignore completes', async () => {
    renderHost();
    let resolveIgnore!: () => void;
    act(() =>
      openObjectClassificationWizard({
        gameId: 'game-1',
        objectIds: [],
        initialItems: [previewItem('object-old', 'Old suggestion', null)],
        onIgnore: () =>
          new Promise<void>((resolve) => {
            resolveIgnore = resolve;
          }),
      }),
    );
    await screen.findByText('Old suggestion');
    fireEvent.click(screen.getByRole('button', { name: 'classification_ignore_suggestion' }));

    let resolveCatalog!: (entries: CanonicalClassificationCatalogEntry[]) => void;
    mocks.listCanonicalClassificationCatalog.mockReturnValue(
      new Promise((resolve) => {
        resolveCatalog = resolve;
      }),
    );
    act(() =>
      openObjectClassificationWizard({
        gameId: 'game-2',
        objectIds: [],
        initialItems: [previewItem('object-current', 'Current launch', null)],
      }),
    );
    const cancelButton = screen.getByRole('button', { name: 'common:actions.cancel' });
    await act(async () => resolveIgnore());

    expect(cancelButton).toBeDisabled();
    await act(async () => resolveCatalog([raiden]));
    expect(await screen.findByText('Current launch')).toBeInTheDocument();
    expect(cancelButton).toBeEnabled();
  });

  it('does not toast an ignore failure after its launch is superseded', async () => {
    renderHost();
    let rejectIgnore!: (error: Error) => void;
    act(() =>
      openObjectClassificationWizard({
        gameId: 'game-1',
        objectIds: [],
        initialItems: [previewItem('object-old', 'Old suggestion', null)],
        onIgnore: () =>
          new Promise<void>((_, reject) => {
            rejectIgnore = reject;
          }),
      }),
    );
    await screen.findByText('Old suggestion');
    fireEvent.click(screen.getByRole('button', { name: 'classification_ignore_suggestion' }));

    act(() =>
      openObjectClassificationWizard({
        gameId: 'game-2',
        objectIds: [],
        initialItems: [previewItem('object-current', 'Current launch', null)],
      }),
    );
    await screen.findByText('Current launch');
    await act(async () => {
      rejectIgnore(new Error('obsolete ignore failure'));
      await Promise.resolve();
    });

    expect(mocks.toastError).not.toHaveBeenCalled();
    expect(screen.getByText('Current launch')).toBeInTheDocument();
  });
});
