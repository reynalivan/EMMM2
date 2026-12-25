import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import commonEn from '../../../shared/i18n/locales/en/common.json';
import commonId from '../../../shared/i18n/locales/id/common.json';
import commonZh from '../../../shared/i18n/locales/zh/common.json';
import { AdvancedKeybindModal } from '@/shared/ui/keybind';

const translationValues = vi.hoisted<Record<string, string>>(() => ({
  'common:actions.apply': 'Apply',
}));

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => translationValues[key] ?? key,
  }),
}));

describe('AdvancedKeybindModal', () => {
  it('renders the localized Apply action instead of the raw translation key', () => {
    render(
      <AdvancedKeybindModal
        isOpen
        initialValue="no_modifiers p"
        onClose={vi.fn()}
        onApply={vi.fn()}
      />,
    );

    expect(screen.getByRole('button', { name: 'Apply' })).toBeInTheDocument();
    expect(screen.queryByText('common:actions.apply')).not.toBeInTheDocument();
  });

  it.each([
    ['English', commonEn.actions.apply, 'Apply'],
    ['Indonesian', commonId.actions.apply, 'Terapkan'],
    ['Chinese', commonZh.actions.apply, '应用'],
  ])('defines the Apply translation for %s', (_locale, value, expected) => {
    expect(value).toBe(expected);
  });

  it('captures a key combo, updates state on reopen, and applies formatted value', () => {
    const onApply = vi.fn();
    const onClose = vi.fn();
    const { rerender } = render(
      <AdvancedKeybindModal isOpen initialValue="F1" onClose={onClose} onApply={onApply} />,
    );

    const captureZone = screen
      .getByText('preview:ini_editor.press_key_combo')
      .closest('[tabindex="0"]');
    expect(captureZone).not.toBeNull();
    fireEvent.keyDown(captureZone!, {
      key: 'k',
      code: 'KeyK',
      ctrlKey: true,
      altKey: false,
      shiftKey: false,
    });
    fireEvent.click(screen.getByRole('button', { name: 'Apply' }));

    expect(onApply).toHaveBeenCalledWith('ctrl no_alt no_shift K');
    expect(onClose).toHaveBeenCalledOnce();

    rerender(
      <AdvancedKeybindModal isOpen initialValue="alt F4" onClose={onClose} onApply={onApply} />,
    );
    expect(screen.getByText('alt F4')).toBeInTheDocument();
  });

  it('displays human-friendly keycap labels for VK_OEM_* while saving raw token', () => {
    const onApply = vi.fn();
    render(
      <AdvancedKeybindModal isOpen initialValue="VK_OEM_3" onClose={vi.fn()} onApply={onApply} />,
    );

    expect(screen.getByText('(`)')).toBeInTheDocument();

    const captureZone = screen
      .getByText('preview:ini_editor.press_key_combo')
      .closest('[tabindex="0"]');
    expect(captureZone).not.toBeNull();
    fireEvent.keyDown(captureZone!, {
      key: '`',
      code: 'Backquote',
      ctrlKey: false,
      altKey: false,
      shiftKey: false,
    });

    expect(screen.getByText('`')).toBeInTheDocument();
    expect(screen.getByText('(VK_OEM_3)')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Apply' }));
    expect(onApply).toHaveBeenCalledWith('no_ctrl no_alt no_shift VK_OEM_3');
  });
});
