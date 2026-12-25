import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '../../../../tests/testing/test-utils';
import { computePreviewBoxPercent } from '../../utils/keyViewerLayoutMath';
import { KeyViewerPositionCanvas } from './KeyViewerPositionCanvas';

describe('KeyViewerPositionCanvas', () => {
  it('shrinks preview width on 21:9 ultrawide compared to 16:9', () => {
    const standard = computePreviewBoxPercent({
      position: 'top_right',
      aspectRatio: 'standard_16x9',
      widthPct: 20,
      offsetXPct: 0,
      offsetYPct: 0,
    });
    const ultrawide = computePreviewBoxPercent({
      position: 'top_right',
      aspectRatio: 'ultrawide_21x9',
      widthPct: 20,
      offsetXPct: 0,
      offsetYPct: 0,
    });

    expect(standard.widthPct).toBeCloseTo(20, 2);
    expect(ultrawide.widthPct).toBeLessThan(standard.widthPct);
  });

  it('clamps extreme positive offsets cleanly within the safe viewport', () => {
    const clamped = computePreviewBoxPercent({
      position: 'top_right',
      aspectRatio: 'ultrawide_21x9',
      widthPct: 20,
      offsetXPct: 40,
      offsetYPct: 40,
    });

    expect(clamped.leftPct + clamped.widthPct).toBeCloseTo(99, 2);
    expect(clamped.topPct).toBeCloseTo(1, 2);
  });

  it('nudges and resets offsets through interactive controls', () => {
    const onOffsetChange = vi.fn();
    const onResetOffsets = vi.fn();

    render(
      <KeyViewerPositionCanvas
        position="bottom_left"
        aspectRatio="standard_16x9"
        widthPct={20}
        offsetXPct={10}
        offsetYPct={-5}
        onOffsetChange={onOffsetChange}
        onResetOffsets={onResetOffsets}
      />,
    );

    expect(screen.getByText('Offset X: 10% · Y: -5%')).toBeInTheDocument();
    expect(screen.getByTestId('keyviewer-position-status')).toHaveTextContent('Custom');

    fireEvent.click(screen.getByRole('button', { name: 'Nudge right' }));
    expect(onOffsetChange).toHaveBeenCalledWith(15, -5);

    fireEvent.click(screen.getByRole('button', { name: 'Nudge up' }));
    expect(onOffsetChange).toHaveBeenCalledWith(10, 0);

    fireEvent.click(screen.getByRole('button', { name: 'Reset offset' }));
    expect(onResetOffsets).toHaveBeenCalledOnce();
  });

  it('shows active preset name at zero offset and snaps via preset buttons', () => {
    const onPositionPresetChange = vi.fn();
    render(
      <KeyViewerPositionCanvas
        position="bottom_left"
        aspectRatio="standard_16x9"
        widthPct={20}
        offsetXPct={0}
        offsetYPct={0}
        onPositionPresetChange={onPositionPresetChange}
        onOffsetChange={vi.fn()}
        onResetOffsets={vi.fn()}
      />,
    );

    expect(screen.getByTestId('keyviewer-position-status')).toHaveTextContent('Bottom Left');
    fireEvent.click(screen.getByRole('button', { name: /Top right/i }));
    expect(onPositionPresetChange).toHaveBeenCalledWith('top_right');
  });

  it('supports touch-action-none pointer dragging, pointerCancel, and status banner footprint', () => {
    const onOffsetChange = vi.fn();
    render(
      <KeyViewerPositionCanvas
        position="top_right"
        aspectRatio="compact_16x10"
        widthPct={40}
        offsetXPct={0}
        offsetYPct={0}
        scalePct={120}
        showStatusBanner
        onOffsetChange={onOffsetChange}
        onResetOffsets={vi.fn()}
      />,
    );

    const canvas = screen.getByTestId('keyviewer-position-canvas');
    vi.spyOn(canvas, 'getBoundingClientRect').mockReturnValue({
      x: 0,
      y: 0,
      width: 200,
      height: 100,
      top: 0,
      right: 200,
      bottom: 100,
      left: 0,
      toJSON: () => ({}),
    });

    expect(screen.getByTestId('keyviewer-status-banner-preview')).toBeInTheDocument();

    const dragBox = screen.getByTestId('keyviewer-position-box');
    expect(dragBox.className).toContain('touch-action-none');

    fireEvent.pointerDown(dragBox, { pointerId: 1, clientX: 100, clientY: 50 });
    fireEvent.pointerMove(dragBox, { pointerId: 1, clientX: 90, clientY: 60 });
    expect(onOffsetChange).toHaveBeenCalledWith(-10, -20);

    fireEvent.pointerCancel(dragBox, { pointerId: 1 });
    onOffsetChange.mockClear();
    fireEvent.pointerMove(dragBox, { pointerId: 1, clientX: 70, clientY: 40 });
    expect(onOffsetChange).not.toHaveBeenCalled();
  });

  it('reflects overlay theme and backdrop opacity in the simulated box', () => {
    render(
      <KeyViewerPositionCanvas
        position="bottom_left"
        aspectRatio="standard_16x9"
        widthPct={20}
        offsetXPct={0}
        offsetYPct={0}
        bgOpacityPct={60}
        overlayTheme="amber_contrast"
        onOffsetChange={vi.fn()}
        onResetOffsets={vi.fn()}
      />,
    );

    const dragBox = screen.getByTestId('keyviewer-position-box');
    expect(dragBox.style.backgroundColor).toContain('0.6');
  });
});
