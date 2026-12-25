import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { BindingShareSummary } from '@/shared/lib/keybindingDisplay';
import { SharedKeyIndicator, type SharedKeyLabels } from './SharedKeyIndicator';

const labels: SharedKeyLabels = {
  ariaShared: (count) => `Shared (${count} mods)`,
  ariaSameTarget: (count) => `Same target (${count} mods)`,
  hintActive: 'Usually only the active mod on screen responds.',
  hintSameTarget: 'Multiple enabled mods for the same target share this key.',
  moreCount: (count) => `+${count} more`,
  clickHint: 'Click to rebind this shared key',
};

function makeSummary(overrides: Partial<BindingShareSummary> = {}): BindingShareSummary {
  return {
    signature: '6',
    totalMods: 3,
    sameScopeMods: 0,
    isSameScope: false,
    otherMembers: [
      {
        folderPath: 'E:/Mods/Nicole',
        modName: 'Nicole Outfit',
        sectionName: 'KeySwap_Hat',
        scope: 'nicole',
      },
      {
        folderPath: 'E:/Mods/Amber',
        modName: 'Amber Classic',
        sectionName: 'KeyToggle_Cape',
        scope: 'amber',
      },
    ],
    ...overrides,
  };
}

describe('SharedKeyIndicator', () => {
  it('renders only an icon by default and reveals mod details on hover', () => {
    render(<SharedKeyIndicator summary={makeSummary()} labels={labels} />);

    const trigger = screen.getByRole('button', { name: 'Shared (3 mods)' });
    expect(trigger).toHaveTextContent('');
    expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();

    fireEvent.mouseEnter(trigger);
    const tooltip = screen.getByRole('tooltip');
    expect(tooltip).toHaveTextContent('Shared (3 mods)');
    expect(tooltip).toHaveTextContent('Usually only the active mod on screen responds.');
    expect(tooltip).toHaveTextContent('Nicole Outfit');
    expect(tooltip).toHaveTextContent('Hat');
    expect(tooltip).toHaveTextContent('Amber Classic');

    fireEvent.mouseLeave(trigger);
    expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();
  });

  it('shows compact count when showCount is enabled and truncates long mod lists', () => {
    const onClick = vi.fn();
    const otherMembers = Array.from({ length: 8 }, (_, index) => ({
      folderPath: `E:/Mods/Mod${index}`,
      modName: `Mod ${index + 1}`,
      sectionName: `KeySwap_${index + 1}`,
      scope: 'linnea',
    }));

    render(
      <SharedKeyIndicator
        summary={makeSummary({
          totalMods: 9,
          sameScopeMods: 9,
          isSameScope: true,
          otherMembers,
        })}
        labels={labels}
        showCount
        onClick={onClick}
      />,
    );

    const trigger = screen.getByRole('button', { name: 'Same target (9 mods)' });
    expect(trigger).toHaveTextContent('×9');

    fireEvent.focus(trigger);
    const tooltip = screen.getByRole('tooltip');
    expect(tooltip).toHaveTextContent('Same target (9 mods)');
    expect(tooltip).toHaveTextContent('+2 more');
    expect(tooltip).toHaveTextContent('Click to rebind this shared key');

    fireEvent.click(trigger);
    expect(onClick).toHaveBeenCalledOnce();
  });
});
