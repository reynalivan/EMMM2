import { act, fireEvent, render, screen } from '@testing-library/react';
import type { AnimationSequence } from 'motion/react';
import { useRef } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import SmartDemoStrip from './SmartDemoStrip';

const { play, cancel, finish, pausePlayback, resumePlayback, prefersReducedMotion } = vi.hoisted(
  () => ({
    play: vi.fn(),
    cancel: vi.fn(),
    pausePlayback: vi.fn(),
    resumePlayback: vi.fn(),
    finish: vi.fn<(onFinish: () => void) => void>(),
    prefersReducedMotion: vi.fn(),
  }),
);

vi.mock('motion/react', () => ({
  useAnimate: () => [useRef<HTMLDivElement>(null), play],
}));

vi.mock('../../../../shared/lib/hooks/usePrefersReducedMotion', () => ({
  usePrefersReducedMotion: prefersReducedMotion,
}));

describe('onboarding demo', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    prefersReducedMotion.mockReturnValue(false);
    play.mockImplementation(() => {
      let state = 'running';
      return {
        cancel,
        then: finish,
        get state() {
          return state;
        },
        pause: () => {
          state = 'paused';
          pausePlayback();
        },
        play: () => {
          state = 'running';
          resumePlayback();
        },
      };
    });
  });

  it('loops back to the opening scene without showing tabs', () => {
    render(<SmartDemoStrip />);

    const headings = [
      'Find where a mod belongs',
      'Move a mod to its folder',
      'Turn a mod on or off',
      'Switch a saved setup',
      'See mod keys in game',
    ];
    expect(screen.queryByRole('tablist')).not.toBeInTheDocument();
    for (const [index, title] of headings.entries()) {
      expect(screen.getAllByRole('heading', { level: 2 })).toHaveLength(1);
      expect(screen.getByRole('heading', { name: title })).toBeInTheDocument();
      expect(play).toHaveBeenCalledTimes(index + 1);
      act(() => finish.mock.calls[index][0]());
    }

    expect(screen.getByRole('heading', { name: 'Find where a mod belongs' })).toBeInTheDocument();
    expect(cancel).toHaveBeenCalledTimes(5);
    expect(play).toHaveBeenCalledTimes(6);
    act(() => finish.mock.calls[5][0]());
    expect(screen.getByRole('heading', { name: 'Move a mod to its folder' })).toBeInTheDocument();
  });

  it('pauses and resumes the current scene', () => {
    render(<SmartDemoStrip />);

    fireEvent.click(screen.getByRole('button', { name: 'Pause demo' }));
    expect(pausePlayback).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole('button', { name: 'Resume demo' }));
    expect(resumePlayback).toHaveBeenCalledTimes(1);
    expect(play).toHaveBeenCalledTimes(1);
  });

  it('demonstrates the outfit key before opening KeyViewer', () => {
    render(<SmartDemoStrip />);

    for (let index = 0; index < 4; index += 1) {
      act(() => finish.mock.calls[index][0]());
    }

    const timeline = play.mock.calls[4][0] as AnimationSequence;
    const startOf = (selector: string) => {
      for (const step of timeline) {
        if (Array.isArray(step) && step[0] === selector && typeof step[2]?.at === 'number') {
          return step[2].at;
        }
      }
      throw new Error(`Missing timeline step for ${selector}`);
    };

    expect(startOf('[data-demo-key="outfit"]')).toBeLessThan(startOf('[data-demo-outfit-after]'));
    expect(startOf('[data-demo-outfit-after]')).toBeLessThan(startOf('[data-demo-key="overlay"]'));
    expect(startOf('[data-demo-key="overlay"]')).toBeLessThan(startOf('[data-demo-overlay]'));
  });

  it('shows the opening scene without starting playback for reduced motion', () => {
    prefersReducedMotion.mockReturnValue(true);
    render(<SmartDemoStrip />);

    expect(screen.getByRole('heading', { name: 'Find where a mod belongs' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Pause demo' })).not.toBeInTheDocument();
    expect(play).not.toHaveBeenCalled();
  });
});
