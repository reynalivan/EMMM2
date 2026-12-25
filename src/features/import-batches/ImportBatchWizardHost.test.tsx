import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type {
  ExtractionEvent,
  ImportBatch,
  ImportBatchReport,
} from '../../shared/api/tauri/bindings.gen';
import { ImportBatchWizardHost } from './ImportBatchWizardHost';

const mocks = vi.hoisted(() => {
  class MockChannel<T> {
    onmessage: ((message: T) => void) | null = null;
  }

  return {
    MockChannel,
    analyzeImportBatchWithOptions: vi.fn(),
    createImportBatch: vi.fn(),
    commitImportBatch: vi.fn(),
    cancelImportBatch: vi.fn().mockResolvedValue(undefined),
    getGames: vi.fn(),
    getImportBatch: vi.fn(),
    getLatestResumableImportBatch: vi.fn(),
    getObjectsCmd: vi.fn(),
    refreshImportBatchMatches: vi.fn(),
    openObjectClassificationWizard: vi.fn(),
    retryObjectIdentitySuggestions: vi.fn().mockResolvedValue(undefined),
    previewImportLibraryReadiness: vi.fn().mockResolvedValue({
      reviewStarted: false,
      items: [],
      highCount: 0,
      mediumCount: 0,
    }),
    markImportBatchReviewStarted: vi.fn().mockResolvedValue(undefined),
    publishQueryScopes: vi.fn().mockResolvedValue(undefined),
    toastError: vi.fn(),
    toastWarning: vi.fn(),
  };
});

vi.mock('@tauri-apps/api/core', () => ({ Channel: mocks.MockChannel }));
vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn().mockResolvedValue(vi.fn()),
}));
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, options?: { current?: number; total?: number }) =>
      options?.current === undefined || options.total === undefined
        ? key
        : `${key}:${options.current}:${options.total}`,
  }),
}));
vi.mock('../../shared/api/tauri/bindings', () => ({
  commands: {
    analyzeImportBatchWithOptions: mocks.analyzeImportBatchWithOptions,
    createImportBatch: mocks.createImportBatch,
    commitImportBatch: mocks.commitImportBatch,
    cancelImportBatch: mocks.cancelImportBatch,
    getGames: mocks.getGames,
    getImportBatch: mocks.getImportBatch,
    getLatestResumableImportBatch: mocks.getLatestResumableImportBatch,
    getObjectsCmd: mocks.getObjectsCmd,
    refreshImportBatchMatches: mocks.refreshImportBatchMatches,
    retryObjectIdentitySuggestions: mocks.retryObjectIdentitySuggestions,
    previewImportLibraryReadiness: mocks.previewImportLibraryReadiness,
    markImportBatchReviewStarted: mocks.markImportBatchReviewStarted,
  },
}));
vi.mock('./classificationLauncher', () => ({
  openObjectClassificationWizard: mocks.openObjectClassificationWizard,
}));
vi.mock('@/app/store', () => ({
  useAppStore: (selector: (state: { activeGameId: string | null }) => unknown) =>
    selector({ activeGameId: 'game-1' }),
}));
vi.mock('@/shared/ui/toast', () => ({
  toast: { error: mocks.toastError, warning: mocks.toastWarning },
}));
vi.mock('@/shared/lib/queryRefresh', () => ({
  publishQueryScopes: mocks.publishQueryScopes,
}));
vi.mock('../match-wizard/@x/import-batches', async () => {
  const { needsMetadataRecovery } = await import('../match-wizard/importBatchWizardModel');
  return {
    needsMetadataRecovery,
    ImportBatchWizard: ({
      batch,
      report,
      onCommit,
      onRetry,
      onCancel,
      onReviewRemaining,
    }: {
      batch: ImportBatch;
      report: ImportBatchReport | null;
      onCommit: () => Promise<void>;
      onRetry: (item: ImportBatch['items'][number]) => Promise<boolean | void>;
      onCancel: () => Promise<void>;
      onReviewRemaining: () => void;
    }) => (
      <div data-testid="import-batch-wizard">
        {batch.status}
        {report ? (
          <button onClick={onReviewRemaining}>review remaining</button>
        ) : (
          <>
            <button onClick={() => void onCommit()}>commit</button>
            <button onClick={() => void onRetry(batch.items[0])}>retry first</button>
            <button onClick={() => void onCancel()}>cancel wizard</button>
          </>
        )}
      </div>
    ),
  };
});

function batch(status: ImportBatch['status']): ImportBatch {
  return {
    id: 'batch-1',
    gameId: 'game-1',
    flow: 'auto_import',
    targetMode: 'auto',
    targetObjectId: null,
    targetSubpath: null,
    status,
    sourceArchivePath: 'C:/Downloads/mod.zip',
    createdAt: '2026-08-30T00:00:00Z',
    updatedAt: '2026-08-30T00:00:00Z',
    items: [
      {
        id: 'item-1',
        batchId: 'batch-1',
        sourceKind: 'archive_root',
        sourcePath: 'C:/Downloads/mod.zip',
        stagingPath: null,
        plannedName: 'mod',
        status: 'discovered',
        matchCategory: null,
        subCategory: null,
        classificationMetadata: {},
        sourceMetadata: {},
        categorySuggestions: [],
        canonicalSuggestions: [],
        destinationSuggestions: [],
        selectedEntryKey: null,
        selectedAliasName: null,
        destinationObjectId: null,
        destinationPath: null,
        confidencePercentage: 0,
        confidenceTier: 'no_match',
        identityMatchStatus: 'no_match',
        evidence: [],
        decision: 'pending',
        fingerprint: null,
        archiveSha256: null,
        payloadManifest: null,
        duplicateOfItemId: null,
        targetComparison: null,
        analysisRevision: 0,
        analysisAckRevision: null,
        reviewGate: { reasons: [] },
        diagnostics: [],
        contentKind: 'unknown',
        packageShape: 'single',
        result: null,
        error: null,
      },
    ],
  };
}

async function resumeImport(): Promise<void> {
  const resumeButton = await screen.findByRole('button', { name: 'resume_import' });
  await act(async () => fireEvent.click(resumeButton));
}

describe('ImportBatchWizardHost archive analysis', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.createImportBatch.mockResolvedValue(batch('draft'));
    mocks.getImportBatch.mockResolvedValue(batch('draft'));
    mocks.getObjectsCmd.mockResolvedValue({ objects: [] });
    mocks.getGames.mockResolvedValue([]);
    mocks.getLatestResumableImportBatch.mockResolvedValue(batch('draft'));
    mocks.previewImportLibraryReadiness.mockResolvedValue({
      reviewStarted: false,
      items: [],
      highCount: 0,
      mediumCount: 0,
    });
    localStorage.clear();
  });

  it('returns from a partial report to review and retries the recovery item', async () => {
    const ready = batch('awaiting_review');
    ready.items[0] = { ...ready.items[0], status: 'ready', decision: 'confirm' };
    const pending: ImportBatch = {
      ...ready,
      status: 'partial',
      items: [{ ...ready.items[0], status: 'metadata_pending' }],
    };
    const done: ImportBatch = {
      ...ready,
      status: 'done',
      items: [{ ...ready.items[0], status: 'done' }],
    };
    const partial: ImportBatchReport = {
      batchId: ready.id,
      moved: 1,
      reallocated: 0,
      createdCanonicalFolders: 0,
      skipped: 0,
      collisions: 0,
      metadataPending: 1,
      failed: 0,
    };
    mocks.getLatestResumableImportBatch.mockResolvedValue(ready);
    mocks.getImportBatch.mockResolvedValue(ready);
    mocks.commitImportBatch
      .mockResolvedValueOnce(partial)
      .mockResolvedValueOnce({ ...partial, metadataPending: 0 });
    render(<ImportBatchWizardHost />);
    await resumeImport();
    mocks.getImportBatch.mockResolvedValue(pending);
    fireEvent.click(screen.getByRole('button', { name: 'commit' }));
    await screen.findByRole('button', { name: 'review remaining' });
    expect(screen.getByTestId('import-batch-wizard')).toHaveTextContent('partial');
    fireEvent.click(screen.getByRole('button', { name: 'review remaining' }));
    expect(screen.queryByRole('button', { name: 'review remaining' })).not.toBeInTheDocument();
    mocks.getImportBatch.mockResolvedValue(done);
    fireEvent.click(screen.getByRole('button', { name: 'commit' }));
    await waitFor(() =>
      expect(screen.getByTestId('import-batch-wizard')).toHaveTextContent('done'),
    );
    expect(mocks.commitImportBatch).toHaveBeenNthCalledWith(2, {
      batchId: 'batch-1',
      itemIds: ['item-1'],
      relinkCollectionReferences: false,
    });
  });

  it('uses the options command with nested extraction enabled and surfaces channel progress', async () => {
    let resolveAnalysis: (value: ImportBatch) => void = () => undefined;
    mocks.analyzeImportBatchWithOptions.mockImplementation(
      () => new Promise<ImportBatch>((resolve) => (resolveAnalysis = resolve)),
    );
    await act(async () => {
      render(<ImportBatchWizardHost />);
    });

    await resumeImport();

    await waitFor(() =>
      expect(mocks.analyzeImportBatchWithOptions).toHaveBeenCalledWith(
        { batchId: 'batch-1', password: null, unpackNested: true },
        expect.any(mocks.MockChannel),
      ),
    );
    expect(document.querySelector('.fixed.inset-0')).toHaveClass(
      'z-[var(--workspace-layer-overlay)]',
    );

    const channel = mocks.analyzeImportBatchWithOptions.mock.calls[0][1] as InstanceType<
      typeof mocks.MockChannel<ExtractionEvent>
    >;
    act(() => {
      channel.onmessage?.({
        event: 'fileProgress',
        data: { fileName: 'nested/mod.ini', fileIndex: 2, totalFiles: 4 },
      });
    });

    expect(screen.getByRole('status')).toHaveTextContent('extraction.progress:2:4');
    expect(screen.getByRole('status')).toHaveTextContent('nested/mod.ini');

    await act(async () => resolveAnalysis(batch('awaiting_review')));
    expect(await screen.findByTestId('import-batch-wizard')).toHaveTextContent('awaiting_review');
  });

  it('prompts for an archive password and retries without retaining it in the input', async () => {
    let resolveRetry: (value: ImportBatch) => void = () => undefined;
    mocks.analyzeImportBatchWithOptions
      .mockRejectedValueOnce({ type: 'ArchivePasswordRequired' })
      .mockImplementationOnce(
        () => new Promise<ImportBatch>((resolve) => (resolveRetry = resolve)),
      );
    await act(async () => {
      render(<ImportBatchWizardHost />);
    });

    await resumeImport();

    const dialog = await screen.findByRole('dialog', { name: 'archive_password.title' });
    const passwordInput = screen.getByLabelText('archive_password.label');
    fireEvent.change(passwordInput, { target: { value: 'correct horse battery staple' } });
    fireEvent.submit(dialog.querySelector('form')!);

    await waitFor(() => expect(mocks.analyzeImportBatchWithOptions).toHaveBeenCalledTimes(2));
    expect(mocks.analyzeImportBatchWithOptions.mock.calls[1][0]).toEqual({
      batchId: 'batch-1',
      password: 'correct horse battery staple',
      unpackNested: true,
    });
    expect(passwordInput).toHaveValue('');

    await act(async () => resolveRetry(batch('awaiting_review')));
    await waitFor(() =>
      expect(screen.queryByRole('dialog', { name: 'archive_password.title' })).toBeNull(),
    );
  });

  it('opens Review imports directly without intercepting with the existing-folders preflight prompt', async () => {
    const ready = batch('awaiting_review');
    ready.items[0] = { ...ready.items[0], status: 'ready', decision: 'confirm' };
    mocks.getLatestResumableImportBatch.mockResolvedValue(ready);
    mocks.getImportBatch.mockResolvedValue(ready);
    mocks.previewImportLibraryReadiness.mockResolvedValueOnce({
      reviewStarted: false,
      items: [{ objectId: 'obj-1', objectName: 'Ayaka' }],
      highCount: 1,
      mediumCount: 0,
    });

    render(<ImportBatchWizardHost />);
    await resumeImport();

    expect(await screen.findByTestId('import-batch-wizard')).toHaveTextContent('awaiting_review');
    expect(screen.queryByText('library_preflight.title')).not.toBeInTheDocument();
    expect(mocks.openObjectClassificationWizard).not.toHaveBeenCalled();
    expect(mocks.previewImportLibraryReadiness).not.toHaveBeenCalled();
  });

  it('publishes all workspace query scopes when retrying a metadata recovery item', async () => {
    const recoveryBatch = batch('partial');
    recoveryBatch.items[0] = {
      ...recoveryBatch.items[0],
      status: 'metadata_pending',
      decision: 'confirm',
    };
    const partial: ImportBatchReport = {
      batchId: recoveryBatch.id,
      moved: 0,
      reallocated: 0,
      createdCanonicalFolders: 0,
      skipped: 0,
      collisions: 0,
      metadataPending: 0,
      failed: 0,
    };
    mocks.getLatestResumableImportBatch.mockResolvedValue(recoveryBatch);
    mocks.getImportBatch.mockResolvedValue(recoveryBatch);
    mocks.commitImportBatch.mockResolvedValueOnce(partial);

    render(<ImportBatchWizardHost />);
    await resumeImport();
    await screen.findByRole('button', { name: 'retry first' });
    fireEvent.click(screen.getByRole('button', { name: 'retry first' }));

    await waitFor(() =>
      expect(mocks.commitImportBatch).toHaveBeenCalledWith({
        batchId: 'batch-1',
        itemIds: ['item-1'],
        relinkCollectionReferences: false,
      }),
    );
    expect(mocks.publishQueryScopes).toHaveBeenCalledWith(expect.anything(), [
      'modInbox',
      'workspaceViewModel',
      'objectRows',
      'objectCounts',
      'dashboard',
      'collections',
      'collectionRuntime',
    ]);
  });

  it('closes the password modal and returns to idle when password retry hits a non-password error', async () => {
    mocks.analyzeImportBatchWithOptions
      .mockRejectedValueOnce({ type: 'ArchivePasswordRequired' })
      .mockRejectedValueOnce(new Error('Archive CRC corrupted'));
    await act(async () => {
      render(<ImportBatchWizardHost />);
    });

    await resumeImport();
    const dialog = await screen.findByRole('dialog', { name: 'archive_password.title' });
    fireEvent.change(screen.getByLabelText('archive_password.label'), {
      target: { value: 'secret' },
    });
    fireEvent.submit(dialog.querySelector('form')!);

    await waitFor(() => expect(mocks.toastError).toHaveBeenCalled());
    expect(screen.queryByRole('dialog', { name: 'archive_password.title' })).toBeNull();
    expect(screen.queryByTestId('import-batch-wizard')).toBeNull();
  });
});
