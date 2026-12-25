import { act, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { useGlobalBrowserOverlayActive } from './useGlobalBrowserOverlayActive';

function Probe() {
  const active = useGlobalBrowserOverlayActive();
  return <div data-testid="probe">{active ? 'open' : 'closed'}</div>;
}

describe('useGlobalBrowserOverlayActive', () => {
  it('detects open dialogs and data-browser-overlay markers dynamically', async () => {
    render(<Probe />);
    expect(screen.getByTestId('probe')).toHaveTextContent('closed');

    const dialog = document.createElement('dialog');
    dialog.setAttribute('open', '');
    act(() => {
      document.body.appendChild(dialog);
    });

    await waitFor(() => expect(screen.getByTestId('probe')).toHaveTextContent('open'));

    act(() => {
      dialog.remove();
    });

    await waitFor(() => expect(screen.getByTestId('probe')).toHaveTextContent('closed'));

    const drawer = document.createElement('section');
    drawer.setAttribute('data-browser-overlay', 'true');
    act(() => {
      document.body.appendChild(drawer);
    });

    await waitFor(() => expect(screen.getByTestId('probe')).toHaveTextContent('open'));

    act(() => {
      drawer.remove();
    });

    await waitFor(() => expect(screen.getByTestId('probe')).toHaveTextContent('closed'));
  });
});
