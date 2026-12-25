import { fireEvent, render, screen, waitFor } from '@/tests/testing/test-utils';
import type { ReactNode } from 'react';
import { describe, expect, it, vi } from 'vitest';
import type {
  ImportBatch,
  ImportBatchReport,
  ImportItem,
} from '../../shared/api/tauri/bindings.gen';
import { ImportBatchWizard } from './ImportBatchWizard';
import { buildProceedDecision } from './utils/importBatchDecision';

vi.mock('@tauri-apps/api/core', () => ({ convertFileSrc: (path: string) => path }));
vi.mock('@/shared/ui/liquid', () => ({
  LiquidSurface: ({ children }: { children: ReactNode }) => <div>{children}</div>,
}));
vi.mock('@tanstack/react-virtual', () => ({
  useVirtualizer: (options: { count: number; estimateSize: () => number }) => {
    const size = options.estimateSize();
    return {
      getVirtualItems: () =>
        Array.from({ length: options.count }, (_, index) => ({
          index,
          start: index * size,
          end: (index + 1) * size,
        })),
      getTotalSize: () => options.count * size,
      measureElement: vi.fn(),
    };
  },
}));
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, values?: Record<string, string | number>) => {
      if (key === 'confidence_value') return `${values?.value}% · ${values?.label}`;
      return values?.count === undefined ? key : `${key}:${values.count}`;
    },
  }),
}));

function item(overrides: Partial<ImportItem> = {}): ImportItem {
  return {
    id: 'item-1',
    batchId: 'batch-1',
    sourceKind: 'folder',
    sourcePath: 'C:/Users/Test/Downloads/unknown-mod',
    stagingPath: null,
    plannedName: 'unknown-mod',
    status: 'awaiting_destination',
    matchCategory: 'Other',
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
    ...overrides,
    identityMatchStatus: overrides.identityMatchStatus ?? 'no_match',
    archiveSha256: overrides.archiveSha256 ?? null,
    payloadManifest: overrides.payloadManifest ?? null,
    duplicateOfItemId: overrides.duplicateOfItemId ?? null,
    targetComparison: overrides.targetComparison ?? null,
    analysisRevision: overrides.analysisRevision ?? 0,
    analysisAckRevision: overrides.analysisAckRevision ?? null,
    reviewGate: overrides.reviewGate ?? { reasons: [] },
    diagnostics: overrides.diagnostics ?? [],
    contentKind: overrides.contentKind ?? 'unknown',
    packageShape: overrides.packageShape ?? 'single',
    evidence: overrides.evidence ?? [],
    decision: overrides.decision ?? 'pending',
    fingerprint: overrides.fingerprint ?? null,
    result: overrides.result ?? null,
    error: overrides.error ?? null,
  };
}

function batch(batchItem: ImportItem, additionalItems: ImportItem[] = []): ImportBatch {
  return {
    id: 'batch-1',
    gameId: 'game-1',
    flow: 'auto_import',
    targetMode: 'auto',
    targetObjectId: null,
    targetSubpath: null,
    status: 'awaiting_review',
    sourceArchivePath: null,
    items: [batchItem, ...additionalItems],
    createdAt: '2026-08-28T00:00:00Z',
    updatedAt: '2026-08-28T00:00:00Z',
  };
}

function handlers() {
  return {
    onClassify: vi.fn().mockResolvedValue(undefined),
    onChooseDestination: vi.fn().mockResolvedValue(undefined),
    onChooseManualTarget: vi.fn().mockResolvedValue(undefined),
    onSkip: vi.fn().mockResolvedValue(undefined),
    onRename: vi.fn().mockResolvedValue(undefined),
    onRetry: vi.fn().mockResolvedValue(undefined),
    onOpenInExplorer: vi.fn().mockResolvedValue(undefined),
    onCommit: vi.fn().mockResolvedValue(undefined),
    onCancel: vi.fn().mockResolvedValue(undefined),
    onClose: vi.fn(),
  };
}

describe('ImportBatchWizard', () => {
  it('locks review and prevents duplicate import while commit is pending', async () => {
    let finish: () => void = () => undefined;
    const callbacks = handlers();
    callbacks.onCommit.mockImplementation(
      () =>
        new Promise<void>((resolve) => {
          finish = resolve;
        }),
    );
    render(
      <ImportBatchWizard
        batch={batch(item({ status: 'ready', decision: 'confirm' }))}
        schema={null}
        objects={[]}
        busyItemId={null}
        report={null}
        {...callbacks}
      />,
    );
    const commit = screen.getByRole('button', { name: 'actions.import:1' });
    fireEvent.click(commit);
    fireEvent.click(commit);
    expect(callbacks.onCommit).toHaveBeenCalledOnce();
    expect(screen.queryByRole('table')).not.toBeInTheDocument();
    expect(screen.getByText('importing')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'common:actions.close' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'common:actions.cancel' })).toBeDisabled();
    finish();
    await waitFor(() => expect(screen.queryByText('importing')).not.toBeInTheDocument());
  });
  it('preselects ready high matches but preserves an explicit Skip', () => {
    const high = {
      kind: 'existing_object' as const,
      objectId: 'robin',
      canonicalEntryKey: null,
      folderName: 'Robin',
      targetPath: 'C:/Mods/Robin',
      confidencePercentage: 82,
      confidenceTier: 'high' as const,
      warning: null,
    };
    render(
      <ImportBatchWizard
        batch={batch(
          item({ status: 'ready', decision: 'reallocate', destinationSuggestions: [high] }),
          [
            item({
              id: 'skipped',
              plannedName: 'skipped',
              status: 'skipped',
              decision: 'skip',
              destinationSuggestions: [high],
            }),
          ],
        )}
        schema={null}
        objects={[]}
        busyItemId={null}
        report={null}
        {...handlers()}
      />,
    );
    const rows = screen.getAllByRole('checkbox', { name: 'selection.item' });
    expect(rows[0]).toBeChecked();
    expect(rows[1]).not.toBeChecked();
  });

  it.each([false, true])(
    'replaces review controls with the result overlay (partial: %s)',
    (partial) => {
      const callbacks = handlers();
      const onReviewRemaining = vi.fn();
      const report: ImportBatchReport = {
        batchId: 'batch-1',
        moved: 2,
        reallocated: 1,
        createdCanonicalFolders: 0,
        skipped: 0,
        collisions: 0,
        metadataPending: partial ? 1 : 0,
        failed: 0,
      };
      render(
        <ImportBatchWizard
          batch={batch(
            item({ status: partial ? 'metadata_pending' : 'done', decision: 'confirm' }),
          )}
          schema={null}
          objects={[]}
          busyItemId={null}
          report={report}
          onReviewRemaining={onReviewRemaining}
          {...callbacks}
        />,
      );
      expect(screen.queryByRole('table')).not.toBeInTheDocument();
      expect(screen.queryByPlaceholderText('search_placeholder')).not.toBeInTheDocument();
      expect(screen.queryByRole('button', { name: /filters.high/ })).not.toBeInTheDocument();
      expect(screen.getByText(/result\.imported:3/)).toBeInTheDocument();
      if (partial) {
        fireEvent.click(screen.getByRole('button', { name: 'result.review_remaining' }));
        expect(onReviewRemaining).toHaveBeenCalledOnce();
        expect(screen.queryByText('result.success')).not.toBeInTheDocument();
      } else {
        expect(screen.getByText('result.success')).toBeInTheDocument();
        expect(
          screen.queryByRole('button', { name: 'result.review_remaining' }),
        ).not.toBeInTheDocument();
      }
      fireEvent.click(screen.getByRole('button', { name: 'common:actions.close' }));
      expect(callbacks.onClose).toHaveBeenCalledOnce();
    },
  );

  it('lets the user explicitly classify an item awaiting a category', async () => {
    const batchItem = item({
      status: 'awaiting_category',
      matchCategory: null,
      categorySuggestions: [
        {
          category: 'Weapon',
          subCategory: 'Claymore',
          confidencePercentage: 72,
          confidenceTier: 'medium',
          evidence: [],
          metadata: { element: 'Geo' },
        },
      ],
    });
    const callbacks = handlers();
    render(
      <ImportBatchWizard
        batch={batch(batchItem)}
        schema={{
          categories: [
            {
              name: 'Weapon',
              icon: 'sword',
              color: '#000',
              subcategories: ['Claymore'],
            },
          ],
          filters: [],
        }}
        objects={[]}
        busyItemId={null}
        report={null}
        {...callbacks}
      />,
    );

    expect(screen.getByRole('table')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'source.open_folder' })).toBeInTheDocument();
    fireEvent.change(screen.getByRole('combobox', { name: 'classification_object_type' }), {
      target: { value: 'Weapon' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'actions.confirm' }));

    await waitFor(() =>
      expect(callbacks.onClassify).toHaveBeenCalledWith(batchItem, 'Weapon', 'Claymore', {
        element: 'Geo',
      }),
    );
  });

  it('opens manual destination choice for a no-match item instead of blocking Proceed', async () => {
    render(
      <ImportBatchWizard
        batch={batch(
          item({ reviewGate: { reasons: [{ code: 'identity_no_match', diagnosticCode: null }] } }),
        )}
        schema={null}
        objects={[]}
        busyItemId={null}
        report={null}
        {...handlers()}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: 'actions.proceed' }));

    await waitFor(() => {
      expect(screen.getByPlaceholderText('destination.search_placeholder')).toBeInTheDocument();
    });
  });

  it('edits the source mod name inline and requests rematching', async () => {
    const batchItem = item();
    const callbacks = handlers();
    render(
      <ImportBatchWizard
        batch={batch(batchItem)}
        schema={null}
        objects={[]}
        busyItemId={null}
        report={null}
        {...callbacks}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: 'source.edit_name' }));
    fireEvent.change(screen.getByDisplayValue('unknown-mod'), { target: { value: 'Renamed mod' } });
    fireEvent.click(screen.getByRole('button', { name: 'actions.save_name' }));

    await waitFor(() => expect(callbacks.onRename).toHaveBeenCalledWith(batchItem, 'Renamed mod'));
  });

  it('supports select-all, select-none, and bulk proceed', async () => {
    const suggestion = {
      kind: 'existing_object' as const,
      objectId: 'object-ayaka',
      canonicalEntryKey: 'ayaka',
      folderName: 'Ayaka',
      targetPath: 'C:/Mods/Ayaka/skin',
      confidencePercentage: 91,
      confidenceTier: 'high' as const,
      warning: null,
    };
    const first = item({
      destinationSuggestions: [suggestion],
      canonicalSuggestions: [
        {
          entryKey: 'ayaka',
          name: 'Ayaka',
          matchedAlias: null,
          confidencePercentage: 91,
          confidenceTier: 'high',
          matchStatus: 'auto_matched',
          evidence: [],
        },
      ],
    });
    const second = item({ id: 'item-2', plannedName: 'second', sourcePath: 'C:/Mods/second' });
    const callbacks = handlers();
    render(
      <ImportBatchWizard
        batch={batch(first, [second])}
        schema={null}
        objects={[]}
        busyItemId={null}
        report={null}
        {...callbacks}
      />,
    );

    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'a', ctrlKey: true });
    fireEvent.click(screen.getByRole('button', { name: 'actions.set_proceed' }));

    await waitFor(() =>
      expect(callbacks.onChooseDestination).toHaveBeenCalledWith(first, suggestion, 'confirm'),
    );
    expect(callbacks.onCommit).not.toHaveBeenCalled();

    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'a', ctrlKey: true });
    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'a', ctrlKey: true, shiftKey: true });
    expect(screen.queryByRole('button', { name: 'actions.set_skip' })).not.toBeInTheDocument();
  });

  it('applies bulk proceed to review-gated items with a destination', async () => {
    const suggestion = {
      kind: 'existing_object' as const,
      objectId: 'object-ayaka',
      canonicalEntryKey: 'ayaka',
      folderName: 'Ayaka',
      targetPath: 'C:/Mods/Ayaka/skin',
      confidencePercentage: 91,
      confidenceTier: 'high' as const,
      warning: null,
    };
    const gated = item({
      destinationSuggestions: [suggestion],
      canonicalSuggestions: [
        {
          entryKey: 'ayaka',
          name: 'Ayaka',
          matchedAlias: null,
          confidencePercentage: 91,
          confidenceTier: 'high',
          matchStatus: 'auto_matched',
          evidence: [],
        },
      ],
      reviewGate: {
        reasons: [{ code: 'package_bundle', diagnosticCode: null }],
      },
    });
    const callbacks = handlers();
    render(
      <ImportBatchWizard
        batch={batch(gated, [
          item({
            id: 'item-2',
            plannedName: 'second-mod',
            status: 'skipped',
            decision: 'skip',
          }),
        ])}
        schema={null}
        objects={[]}
        busyItemId={null}
        report={null}
        {...callbacks}
      />,
    );

    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'a', ctrlKey: true });
    fireEvent.click(screen.getByRole('button', { name: 'actions.set_proceed' }));

    await waitFor(() =>
      expect(callbacks.onChooseDestination).toHaveBeenCalledWith(gated, suggestion, 'confirm'),
    );
  });

  it('preselects high-confidence destination suggestions for bulk actions', () => {
    const suggestion = {
      kind: 'existing_object' as const,
      objectId: 'object-robin',
      canonicalEntryKey: null,
      folderName: 'Robin',
      targetPath: 'C:/Mods/Robin/RobinSummertoEdits',
      confidencePercentage: 82,
      confidenceTier: 'high' as const,
      warning: null,
    };
    render(
      <ImportBatchWizard
        batch={batch(
          item({
            destinationSuggestions: [suggestion],
            reviewGate: { reasons: [{ code: 'identity_no_match', diagnosticCode: null }] },
          }),
          [
            item({
              id: 'item-2',
              plannedName: 'second-mod',
              status: 'skipped',
              decision: 'skip',
            }),
          ],
        )}
        schema={null}
        objects={[]}
        busyItemId={null}
        report={null}
        {...handlers()}
      />,
    );

    const checkboxes = screen.getAllByRole('checkbox', { name: 'selection.item' });
    expect(checkboxes[0]).toBeChecked();
    expect(checkboxes[1]).not.toBeChecked();
  });

  it('preselects high-confidence suggestions when analysis completes in the same batch', () => {
    const callbacks = handlers();
    const suggestion = {
      kind: 'existing_object' as const,
      objectId: 'object-robin',
      canonicalEntryKey: null,
      folderName: 'Robin',
      targetPath: 'C:/Mods/Robin/RobinSummertoEdits',
      confidencePercentage: 82,
      confidenceTier: 'high' as const,
      warning: null,
    };
    const other = item({
      id: 'item-2',
      plannedName: 'second-mod',
      status: 'skipped',
      decision: 'skip',
    });
    const initialBatch: ImportBatch = {
      ...batch(item({ status: 'staged' }), [other]),
      status: 'analyzing',
    };
    const { rerender } = render(
      <ImportBatchWizard
        batch={initialBatch}
        schema={null}
        objects={[]}
        busyItemId={null}
        report={null}
        {...callbacks}
      />,
    );

    rerender(
      <ImportBatchWizard
        batch={batch(item({ destinationSuggestions: [suggestion] }), [other])}
        schema={null}
        objects={[]}
        busyItemId={null}
        report={null}
        {...callbacks}
      />,
    );

    const checkboxes = screen.getAllByRole('checkbox', { name: 'selection.item' });
    // 'other' (no_match, reviewWeight 1) sorts before high-confidence item (reviewWeight 4)
    expect(checkboxes[0]).not.toBeChecked();
    expect(checkboxes[1]).toBeChecked();
  });

  it('hides search, sort, filter chips, and bulk checkboxes for a single-item batch', () => {
    render(
      <ImportBatchWizard
        batch={batch(
          item({
            destinationSuggestions: [
              {
                kind: 'existing_object',
                objectId: 'object-yae',
                canonicalEntryKey: null,
                folderName: 'Yae Miko',
                targetPath: 'C:/Mods/Yae Miko',
                confidencePercentage: 57,
                confidenceTier: 'medium',
                matchMethod: 'token_substring',
                warning: null,
              },
            ],
          }),
        )}
        schema={null}
        objects={[]}
        busyItemId={null}
        report={null}
        {...handlers()}
      />,
    );

    expect(screen.queryByPlaceholderText('search_placeholder')).not.toBeInTheDocument();
    expect(screen.queryByRole('combobox', { name: 'sort.label' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /filters\.high/ })).not.toBeInTheDocument();
    expect(screen.queryByRole('checkbox', { name: 'selection.all' })).not.toBeInTheDocument();
    expect(screen.queryByRole('checkbox', { name: 'selection.item' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'actions.proceed' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'actions.skip' })).toBeInTheDocument();
    const moreButton = screen.getByRole('button', { name: 'actions.more' });
    expect(moreButton).toHaveAttribute('aria-expanded', 'false');
    fireEvent.click(moreButton);
    expect(moreButton).toHaveAttribute('aria-expanded', 'true');
    const menu = screen.getByRole('menu');
    expect(menu).toBeInTheDocument();
    fireEvent.click(screen.getByRole('menuitem', { name: 'actions.open' }));
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
  });

  it('hides zero-count filter chips except All in multi-item batches', () => {
    render(
      <ImportBatchWizard
        batch={batch(
          item({
            id: 'item-1',
            destinationSuggestions: [
              {
                kind: 'existing_object',
                objectId: 'object-yae',
                canonicalEntryKey: null,
                folderName: 'Yae Miko',
                targetPath: 'C:/Mods/Yae Miko',
                confidencePercentage: 57,
                confidenceTier: 'medium',
                matchMethod: 'token_substring',
                warning: null,
              },
            ],
          }),
          [
            item({
              id: 'item-2',
              plannedName: 'second-mod',
              destinationSuggestions: [
                {
                  kind: 'existing_object',
                  objectId: 'object-furina',
                  canonicalEntryKey: null,
                  folderName: 'Furina',
                  targetPath: 'C:/Mods/Furina',
                  confidencePercentage: 95,
                  confidenceTier: 'high',
                  matchMethod: 'exact_name',
                  warning: null,
                },
              ],
            }),
          ],
        )}
        schema={null}
        objects={[]}
        busyItemId={null}
        report={null}
        {...handlers()}
      />,
    );

    expect(screen.getByRole('button', { name: /filters\.all/ })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /filters\.high/ })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /filters\.medium/ })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /filters\.low/ })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /filters\.no_match/ })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /filters\.errors/ })).not.toBeInTheDocument();
  });

  it('applies bulk proceed to an item with a retained manual target', async () => {
    const manual = item({
      destinationObjectId: 'object-robin',
      destinationPath: 'C:/Mods/Robin',
    });
    const callbacks = handlers();
    render(
      <ImportBatchWizard
        batch={batch(manual, [
          item({
            id: 'item-2',
            plannedName: 'second-mod',
            status: 'skipped',
            decision: 'skip',
          }),
        ])}
        schema={null}
        objects={[]}
        busyItemId={null}
        report={null}
        {...callbacks}
      />,
    );

    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'a', ctrlKey: true });
    fireEvent.click(screen.getByRole('button', { name: 'actions.set_proceed' }));

    await waitFor(() =>
      expect(callbacks.onChooseManualTarget).toHaveBeenCalledWith(manual, 'object-robin'),
    );
  });

  it('groups duplicate target warnings under one review detail', () => {
    render(
      <ImportBatchWizard
        batch={batch(
          item({
            targetComparison: {
              outcome: 'incomplete',
              targetPath: 'C:/Mods/Ayaka/skin',
              sameFiles: 0,
              changedFiles: 0,
              missingFiles: 0,
              additionalFiles: 0,
              suggestedSeparateName: null,
              reason: 'target inspection incomplete',
            },
            reviewGate: {
              reasons: [{ code: 'target_comparison_incomplete', diagnosticCode: null }],
            },
          }),
        )}
        schema={null}
        objects={[]}
        busyItemId={null}
        report={null}
        {...handlers()}
      />,
    );

    expect(screen.getByText('target_comparison.incomplete')).toBeInTheDocument();
    expect(
      screen.queryByText('review_reasons.target_comparison_incomplete'),
    ).not.toBeInTheDocument();
  });

  it('does not offer Keep separately for an incomplete target comparison', () => {
    render(
      <ImportBatchWizard
        batch={batch(
          item({
            destinationSuggestions: [
              {
                kind: 'existing_object',
                objectId: 'object-robin',
                canonicalEntryKey: null,
                folderName: 'Robin',
                targetPath: 'C:/Mods/Robin',
                confidencePercentage: 82,
                confidenceTier: 'high',
                warning: null,
              },
            ],
            targetComparison: {
              outcome: 'incomplete',
              targetPath: 'C:/Mods/Robin/RobinSummertoEdits',
              sameFiles: 0,
              changedFiles: 0,
              missingFiles: 0,
              additionalFiles: 0,
              suggestedSeparateName: 'RobinSummertoEdits (2)',
              reason: 'target inspection incomplete',
            },
          }),
        )}
        schema={null}
        objects={[]}
        busyItemId={null}
        report={null}
        {...handlers()}
      />,
    );

    expect(screen.queryByRole('button', { name: /actions.keep_separate/ })).not.toBeInTheDocument();
  });

  it('hides resolved review details once a high-confidence item is ready', () => {
    render(
      <ImportBatchWizard
        batch={batch(
          item({
            status: 'ready',
            decision: 'reallocate',
            destinationObjectId: 'object-robin',
            destinationPath: 'C:/Mods/Robin',
            destinationSuggestions: [
              {
                kind: 'existing_object',
                objectId: 'object-robin',
                canonicalEntryKey: null,
                folderName: 'Robin',
                targetPath: 'C:/Mods/Robin',
                confidencePercentage: 82,
                confidenceTier: 'high',
                warning: null,
              },
            ],
            reviewGate: { reasons: [{ code: 'identity_no_match', diagnosticCode: null }] },
          }),
        )}
        schema={null}
        objects={[]}
        busyItemId={null}
        report={null}
        {...handlers()}
      />,
    );

    expect(screen.queryByText('review_reasons.identity_no_match')).not.toBeInTheDocument();
  });

  it('portals the destination dropdown inside the modal dialog so options stay clickable', async () => {
    const callbacks = handlers();
    const first = {
      kind: 'existing_object' as const,
      objectId: 'object-yae',
      canonicalEntryKey: null,
      folderName: 'Yae Miko',
      targetPath: 'C:/Mods/Yae Miko',
      confidencePercentage: 57,
      confidenceTier: 'medium' as const,
      matchMethod: 'token_substring' as const,
      warning: null,
    };
    const second = {
      kind: 'existing_object' as const,
      objectId: 'object-furina',
      canonicalEntryKey: null,
      folderName: 'Furina',
      targetPath: 'C:/Mods/Furina',
      confidencePercentage: 50,
      confidenceTier: 'medium' as const,
      matchMethod: 'fuzzy_name' as const,
      warning: null,
    };
    render(
      <ImportBatchWizard
        batch={batch(item({ destinationSuggestions: [first, second] }))}
        schema={null}
        objects={[]}
        busyItemId={null}
        report={null}
        {...callbacks}
      />,
    );

    const dialog = screen.getByRole('dialog');
    fireEvent.click(screen.getByRole('button', { name: /Yae Miko/ }));

    const searchInput = await screen.findByPlaceholderText('destination.search_placeholder');
    expect(dialog).toContainElement(searchInput);

    const furinaOption = screen.getByRole('button', { name: /Furina/ });
    expect(dialog).toContainElement(furinaOption);
    fireEvent.click(furinaOption);

    await waitFor(() =>
      expect(callbacks.onChooseDestination).toHaveBeenCalledWith(
        expect.objectContaining({ id: 'item-1' }),
        second,
        expect.any(String),
      ),
    );
  });

  it('hides redundant identity confirmation notes and expands extra inline notes', () => {
    render(
      <ImportBatchWizard
        batch={batch(
          item({
            reviewGate: {
              reasons: [
                { code: 'identity_needs_confirmation', diagnosticCode: null },
                { code: 'package_bundle', diagnosticCode: null },
                { code: 'incomplete_inspection', diagnosticCode: null },
              ],
            },
          }),
        )}
        schema={null}
        objects={[]}
        busyItemId={null}
        report={null}
        {...handlers()}
      />,
    );

    expect(
      screen.queryByText('review_reasons.identity_needs_confirmation'),
    ).not.toBeInTheDocument();
    expect(screen.getByText('review_reasons.package_bundle')).toBeInTheDocument();
    expect(screen.queryByText('review_reasons.incomplete_inspection')).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'review.more:1' }));
    expect(screen.getByText('review_reasons.incomplete_inspection')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'review.less' }));
    expect(screen.queryByText('review_reasons.incomplete_inspection')).not.toBeInTheDocument();
  });

  it('labels an unselected canonical destination as a canonical match', () => {
    render(
      <ImportBatchWizard
        batch={batch(
          item({
            confidencePercentage: 92,
            confidenceTier: 'high',
            destinationSuggestions: [
              {
                kind: 'create_canonical',
                objectId: null,
                canonicalEntryKey: 'robin',
                folderName: 'Robin',
                targetPath: 'C:/Mods/Robin/RobinSummertoEdits',
                confidencePercentage: 92,
                confidenceTier: 'high',
                matchMethod: 'no_name_match',
                warning: null,
              },
            ],
          }),
        )}
        schema={null}
        objects={[]}
        busyItemId={null}
        report={null}
        {...handlers()}
      />,
    );

    expect(screen.getByText(/match_methods\.canonical_identity/)).toBeInTheDocument();
    expect(screen.queryByText(/match_methods\.no_name_match/)).not.toBeInTheDocument();
  });

  it('shows the selected manual destination confidence instead of the source confidence', () => {
    render(
      <ImportBatchWizard
        batch={batch(
          item({
            decision: 'confirm',
            destinationObjectId: 'object-herta',
            destinationPath: 'C:/Mods/Herta/RobinSummertoEdits',
            confidencePercentage: 92,
            confidenceTier: 'high',
            destinationSuggestions: [
              {
                kind: 'create_canonical',
                objectId: null,
                canonicalEntryKey: 'robin',
                folderName: 'Robin',
                targetPath: 'C:/Mods/Robin/RobinSummertoEdits',
                confidencePercentage: 92,
                confidenceTier: 'high',
                matchMethod: 'no_name_match',
                warning: null,
              },
            ],
          }),
        )}
        schema={null}
        objects={[
          {
            id: 'object-herta',
            name: 'herta',
            folder_path: 'C:/Mods/Herta',
            matched_entry_key: null,
            matched_alias_name: null,
            matched_confidence: null,
            matched_reason: null,
            matched_source: null,
            object_type: 'Other',
            randomizer_mode: null,
            sub_category: null,
            status: 1,
            metadata: '{}',
            tags: '[]',
            hash_db: null,
            custom_skins: null,
            is_pinned: false,
            is_auto_sync: false,
            thumbnail_path: null,
            created_at: null,
            mod_count: 0,
            enabled_count: 0,
            safe_mod_count: 0,
            unsafe_mod_count: 0,
            unclassified_mod_count: 0,
            available_update_count: 0,
            is_object_disabled: false,
            has_naming_conflict: false,
            active_mod_paths: null,
          },
        ]}
        busyItemId={null}
        report={null}
        {...handlers()}
      />,
    );

    expect(screen.getByText('match_tooltip.manual')).toBeInTheDocument();
    expect(screen.queryByText('0% · confidence.no_match')).not.toBeInTheDocument();
    expect(screen.queryByText('92% · confidence.high')).not.toBeInTheDocument();
  });

  it('selects a ranked destination from the searchable dropdown', async () => {
    const suggestion = {
      kind: 'existing_object' as const,
      objectId: 'object-raiden',
      canonicalEntryKey: 'raiden-shogun',
      folderName: 'Raiden Shogun',
      targetPath: 'C:/Mods/Raiden Shogun/skin',
      confidencePercentage: 72,
      confidenceTier: 'medium' as const,
      warning: null,
    };
    const batchItem = item({
      status: 'skipped',
      decision: 'skip',
      destinationSuggestions: [suggestion],
    });
    const callbacks = handlers();
    render(
      <ImportBatchWizard
        batch={batch(batchItem)}
        schema={null}
        objects={[]}
        busyItemId={null}
        report={null}
        {...callbacks}
      />,
    );

    fireEvent.click(screen.getByRole('button', { name: /Raiden Shogun/ }));
    fireEvent.click(screen.getAllByRole('button', { name: /Raiden Shogun/ })[1]);

    await waitFor(() =>
      expect(callbacks.onChooseDestination).toHaveBeenCalledWith(batchItem, suggestion, 'confirm'),
    );
  });

  it('keeps recovery items commit-ready', async () => {
    const callbacks = handlers();
    render(
      <ImportBatchWizard
        batch={batch(
          item({
            status: 'metadata_pending',
            decision: 'confirm',
            destinationPath: 'C:/Mods/Ayaka/skin',
            error: 'metadata write interrupted',
          }),
        )}
        schema={null}
        objects={[]}
        busyItemId={null}
        report={null}
        {...callbacks}
      />,
    );

    fireEvent.click(screen.getAllByRole('button', { name: 'actions.resume' })[1]);
    await waitFor(() => expect(callbacks.onCommit).toHaveBeenCalledTimes(1));
  });

  it('localizes archive errors without exposing OS diagnostics', () => {
    render(
      <ImportBatchWizard
        batch={batch(
          item({
            status: 'failed',
            error:
              "Validation error: Unsupported archive: Extraction error: OS Error 42 (FormatMessageW returned error 317) 'Declared dictionary size is not supported'",
          }),
        )}
        schema={null}
        objects={[]}
        busyItemId={null}
        report={null}
        {...handlers()}
      />,
    );

    expect(screen.getByText('errors.archive.dictionary_too_large')).toBeInTheDocument();
    expect(screen.queryByText(/FormatMessageW/)).not.toBeInTheDocument();
  });

  it('disables Proceed/Skip when awaiting category and keeps inline rename open on failure', async () => {
    const callbacks = handlers();
    callbacks.onRename.mockResolvedValueOnce(false);
    const awaitingCategoryItem = item({ status: 'awaiting_category', matchCategory: null });
    render(
      <ImportBatchWizard
        batch={batch(awaitingCategoryItem)}
        schema={null}
        objects={[]}
        busyItemId={null}
        report={null}
        {...callbacks}
      />,
    );

    expect(screen.getByRole('button', { name: 'actions.proceed' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'actions.skip' })).toBeDisabled();

    fireEvent.click(screen.getByRole('button', { name: 'source.edit_name' }));
    fireEvent.change(screen.getByDisplayValue('unknown-mod'), { target: { value: 'New Name' } });
    fireEvent.click(screen.getByRole('button', { name: 'actions.save_name' }));

    await waitFor(() =>
      expect(callbacks.onRename).toHaveBeenCalledWith(awaitingCategoryItem, 'New Name'),
    );
    expect(screen.getByDisplayValue('New Name')).toBeInTheDocument();
  });

  it('preserves existing manual destinationObjectId during bulk proceed', async () => {
    const topSuggestion = {
      kind: 'existing_object' as const,
      objectId: 'object-top',
      canonicalEntryKey: null,
      folderName: 'Top Suggested',
      targetPath: 'C:/Mods/Top Suggested',
      confidencePercentage: 82,
      confidenceTier: 'high' as const,
      warning: null,
    };
    const skippedWithManualTarget = item({
      status: 'skipped',
      decision: 'skip',
      destinationObjectId: 'object-manual',
      destinationPath: null,
      destinationSuggestions: [topSuggestion],
    });
    const callbacks = handlers();
    render(
      <ImportBatchWizard
        batch={batch(skippedWithManualTarget, [
          item({
            id: 'item-2',
            plannedName: 'second-mod',
            status: 'skipped',
            decision: 'skip',
          }),
        ])}
        schema={null}
        objects={[]}
        busyItemId={null}
        report={null}
        {...callbacks}
      />,
    );

    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'a', ctrlKey: true });
    fireEvent.click(screen.getByRole('button', { name: 'actions.set_proceed' }));

    await waitFor(() =>
      expect(callbacks.onChooseManualTarget).toHaveBeenCalledWith(
        skippedWithManualTarget,
        'object-manual',
      ),
    );
    expect(callbacks.onChooseDestination).not.toHaveBeenCalled();
  });

  it('offers one-click skip failed on partial batches without touching ready items', async () => {
    const readyItem = item({ id: 'item-ready', status: 'ready', decision: 'confirm' });
    const failedItem = item({
      id: 'item-failed',
      status: 'failed',
      error: 'Corrupted archive',
      result: 'recovery_requires_repair',
    });
    const callbacks = handlers();
    render(
      <ImportBatchWizard
        batch={{ ...batch(readyItem, [failedItem]), status: 'partial' }}
        schema={null}
        objects={[]}
        busyItemId={null}
        report={null}
        {...callbacks}
      />,
    );

    const skipFailedButton = screen.getByRole('button', { name: 'actions.skip_failed:1' });
    fireEvent.click(skipFailedButton);

    await waitFor(() => expect(callbacks.onSkip).toHaveBeenCalledExactlyOnceWith(failedItem));
  });

  it('batches bulk proceed and bulk skip through onChooseDecisionsBatch when provided', async () => {
    const suggestionOne = {
      kind: 'existing_object' as const,
      objectId: 'object-ayaka',
      canonicalEntryKey: 'character:ayaka',
      folderName: 'Ayaka',
      targetPath: 'C:/Mods/Ayaka/One',
      confidencePercentage: 92,
      confidenceTier: 'high' as const,
      warning: null,
    };
    const itemOne = item({
      id: 'item-1',
      status: 'awaiting_destination',
      destinationSuggestions: [suggestionOne],
      canonicalSuggestions: [
        {
          entryKey: 'character:ayaka',
          name: 'Kamisato Ayaka',
          matchedAlias: 'Ayaka',
          confidencePercentage: 92,
          confidenceTier: 'high',
          evidence: [],
        },
      ],
    });
    const itemTwo = item({
      id: 'item-2',
      status: 'awaiting_destination',
      destinationObjectId: 'object-manual',
      destinationSuggestions: [],
    });
    const onChooseDecisionsBatch = vi.fn().mockResolvedValue(true);
    const callbacks = handlers();
    render(
      <ImportBatchWizard
        batch={batch(itemOne, [itemTwo])}
        schema={null}
        objects={[]}
        busyItemId={null}
        report={null}
        {...callbacks}
        onChooseDecisionsBatch={onChooseDecisionsBatch}
      />,
    );

    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'a', ctrlKey: true });
    fireEvent.click(screen.getByRole('button', { name: 'actions.set_proceed' }));

    await waitFor(() =>
      expect(onChooseDecisionsBatch).toHaveBeenCalledWith([
        {
          itemId: 'item-1',
          decision: 'confirm',
          destinationObjectId: 'object-ayaka',
          destinationPath: 'C:/Mods/Ayaka/One',
          canonicalEntryKey: 'character:ayaka',
          matchedAlias: 'Ayaka',
        },
        {
          itemId: 'item-2',
          decision: 'reallocate',
          destinationObjectId: 'object-manual',
          destinationPath: null,
          canonicalEntryKey: null,
          matchedAlias: null,
        },
      ]),
    );
    expect(callbacks.onChooseDestination).not.toHaveBeenCalled();
    expect(callbacks.onChooseManualTarget).not.toHaveBeenCalled();

    onChooseDecisionsBatch.mockClear();
    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'a', ctrlKey: true });
    fireEvent.click(screen.getByRole('button', { name: 'actions.set_skip' }));

    await waitFor(() =>
      expect(onChooseDecisionsBatch).toHaveBeenCalledWith([
        {
          itemId: 'item-1',
          decision: 'skip',
          destinationObjectId: null,
          destinationPath: null,
          canonicalEntryKey: null,
          matchedAlias: null,
        },
        {
          itemId: 'item-2',
          decision: 'skip',
          destinationObjectId: null,
          destinationPath: null,
          canonicalEntryKey: null,
          matchedAlias: null,
        },
      ]),
    );
    expect(callbacks.onSkip).not.toHaveBeenCalled();
  });

  it('buildProceedDecision preserves manual destinationObjectId not in destinationSuggestions', () => {
    const topSuggestion = {
      kind: 'existing_object' as const,
      objectId: 'object-suggested',
      canonicalEntryKey: 'char:suggested',
      folderName: 'Suggested',
      targetPath: 'C:/Mods/Suggested',
      confidencePercentage: 90,
      confidenceTier: 'high' as const,
      warning: null,
    };
    const manualItem = item({
      id: 'item-manual',
      destinationObjectId: 'object-manual',
      destinationSuggestions: [topSuggestion],
    });
    expect(buildProceedDecision(batch(manualItem), manualItem)).toEqual({
      itemId: 'item-manual',
      decision: 'reallocate',
      destinationObjectId: 'object-manual',
      destinationPath: null,
      canonicalEntryKey: null,
      matchedAlias: null,
    });
  });

  it('keeps table rows mounted during single-item busyItemId', () => {
    const first = item({ id: 'item-1', plannedName: 'First Mod' });
    const second = item({ id: 'item-2', plannedName: 'Second Mod' });
    render(
      <ImportBatchWizard
        batch={batch(first, [second])}
        schema={null}
        objects={[]}
        busyItemId="item-1"
        report={null}
        {...handlers()}
      />,
    );

    expect(screen.getByRole('table')).toBeInTheDocument();
    expect(screen.queryByText('analyzing')).not.toBeInTheDocument();
    expect(screen.getByText('First Mod')).toBeInTheDocument();
    expect(screen.getByText('Second Mod')).toBeInTheDocument();
  });

  it('shows recovery items with non-null error in their confidence filter', () => {
    const recoveryItem = item({
      id: 'item-recovery',
      plannedName: 'Recovery Mod',
      status: 'metadata_pending',
      error: 'metadata write interrupted',
      confidencePercentage: 90,
      confidenceTier: 'high',
      destinationSuggestions: [
        {
          kind: 'existing_object',
          objectId: 'object-ayaka',
          canonicalEntryKey: null,
          folderName: 'Ayaka',
          targetPath: 'C:/Mods/Ayaka',
          confidencePercentage: 90,
          confidenceTier: 'high',
          warning: null,
        },
      ],
    });
    const otherItem = item({
      id: 'item-other',
      plannedName: 'Other Mod',
      status: 'awaiting_destination',
      confidencePercentage: 0,
      confidenceTier: 'no_match',
    });
    render(
      <ImportBatchWizard
        batch={batch(recoveryItem, [otherItem])}
        schema={null}
        objects={[]}
        busyItemId={null}
        report={null}
        {...handlers()}
      />,
    );

    const highFilter = screen.getByRole('button', { name: /filters\.high/ });
    expect(highFilter).toHaveTextContent('1');
    fireEvent.click(highFilter);
    expect(screen.getByText('Recovery Mod')).toBeInTheDocument();
    expect(screen.queryByText('Other Mod')).not.toBeInTheDocument();
  });
});
