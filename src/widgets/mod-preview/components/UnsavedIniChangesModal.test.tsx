import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import UnsavedIniChangesModal from './UnsavedIniChangesModal';

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}));

describe('UnsavedIniChangesModal', () => {
  it('blocks close/cancel/save actions while saving and blocks save when validation errors exist', () => {
    const onCancel = vi.fn();
    const onDiscard = vi.fn();
    const onSave = vi.fn();
    const { container, rerender } = render(
      <UnsavedIniChangesModal
        open
        isSaving
        hasValidationErrors={false}
        onSave={onSave}
        onDiscard={onDiscard}
        onCancel={onCancel}
      />,
    );

    expect(screen.getByRole('button', { name: 'common:actions.cancel' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'common:actions.discard' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'modals.unsaved.saving' })).toBeDisabled();
    const dialog = container.querySelector('dialog')!;
    fireEvent(dialog, new Event('close'));
    expect(onCancel).not.toHaveBeenCalled();

    rerender(
      <UnsavedIniChangesModal
        open
        isSaving={false}
        hasValidationErrors
        onSave={onSave}
        onDiscard={onDiscard}
        onCancel={onCancel}
      />,
    );
    expect(screen.getByRole('button', { name: 'common:actions.save' })).toBeDisabled();
    fireEvent(dialog, new Event('close'));
    expect(onCancel).toHaveBeenCalledOnce();
  });
});
