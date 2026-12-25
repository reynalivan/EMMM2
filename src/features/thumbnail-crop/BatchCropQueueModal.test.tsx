import { describe, expect, it, vi } from 'vitest';
import { render, screen } from '@/tests/testing/test-utils';
import { BatchCropQueueModal } from './BatchCropQueueModal';
import { createInitialBatchDecisions } from './batchCropQueueState';

describe('BatchCropQueueModal', () => {
  it('initializes decisions with default or existing crops', () => {
    const out = createInitialBatchDecisions([
      {
        id: 'a',
        label: 'A',
        imageUrl: 'asset://a.webp',
        targetAspectRatio: 1,
      },
      {
        id: 'b',
        label: 'B',
        imageUrl: 'asset://b.webp',
        targetAspectRatio: 1.5,
        initialCrop: { x: 0.25, y: 0.75, scale: 1.2 },
      },
    ]);

    expect(out.a).toEqual({
      id: 'a',
      status: 'pending',
      crop: { x: 0.5, y: 0.5, scale: 1 },
    });
    expect(out.b).toEqual({
      id: 'b',
      status: 'pending',
      crop: { x: 0.25, y: 0.75, scale: 1.2 },
    });
  });

  it('hides the delete action when allowDelete is false', () => {
    render(
      <BatchCropQueueModal
        open
        allowDelete={false}
        items={[
          {
            id: 'a',
            label: 'Mod A',
            imageUrl: 'asset://a.webp',
            targetAspectRatio: 1,
          },
        ]}
        onClose={vi.fn()}
        onApply={vi.fn()}
      />,
    );

    expect(screen.queryByRole('button', { name: /Delete/i })).not.toBeInTheDocument();
  });
});
