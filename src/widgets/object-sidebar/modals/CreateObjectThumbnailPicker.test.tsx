import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CreateObjectThumbnailPicker } from './CreateObjectThumbnailPicker';

const mockToast = vi.hoisted(() => ({
  warning: vi.fn(),
  error: vi.fn(),
  success: vi.fn(),
}));

vi.mock('@/shared/ui/toast', () => ({ toast: mockToast }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn() }));
vi.mock('@tauri-apps/api/core', () => ({ convertFileSrc: (p: string) => `asset://${p}` }));
vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}));

describe('CreateObjectThumbnailPicker', () => {
  let revokeObjectURL: ReturnType<typeof vi.spyOn>;

  beforeEach(() => {
    vi.clearAllMocks();
    vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:mock-preview');
    revokeObjectURL = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {});
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('accepts only https URLs and blocks non-https schemes', () => {
    const onChange = vi.fn();
    render(<CreateObjectThumbnailPicker thumbnail={null} onChange={onChange} />);

    const input = screen.getByLabelText('create_modal.thumbnail.url_placeholder');
    const addButton = screen.getByText('create_modal.thumbnail.use_url');

    fireEvent.change(input, { target: { value: 'http://example.com/preview.png' } });
    fireEvent.click(addButton);
    expect(onChange).not.toHaveBeenCalled();
    expect(mockToast.warning).toHaveBeenCalledWith('create_modal.thumbnail.invalid_url');

    fireEvent.change(input, { target: { value: 'https://example.com/preview.png' } });
    fireEvent.click(addButton);
    expect(onChange).toHaveBeenCalledWith({
      kind: 'url',
      url: 'https://example.com/preview.png',
      previewSrc: 'https://example.com/preview.png',
    });
  });

  it('revokes clipboard blob URLs on unmount and swaps broken images to fallback icon', async () => {
    const onChange = vi.fn();
    const { rerender, unmount } = render(
      <CreateObjectThumbnailPicker
        thumbnail={{ kind: 'clipboard', image_data: [1, 2, 3], previewSrc: 'blob:first' }}
        onChange={onChange}
      />,
    );

    const img = screen.getByAltText('create_modal.thumbnail.alt');
    fireEvent.error(img);
    expect(screen.queryByAltText('create_modal.thumbnail.alt')).toBeNull();

    rerender(
      <CreateObjectThumbnailPicker
        thumbnail={{
          kind: 'url',
          url: 'https://example.com/a.png',
          previewSrc: 'https://example.com/a.png',
        }}
        onChange={onChange}
      />,
    );
    await waitFor(() => expect(revokeObjectURL).toHaveBeenCalledWith('blob:first'));
    expect(screen.getByAltText('create_modal.thumbnail.alt')).toHaveAttribute(
      'src',
      'https://example.com/a.png',
    );
    unmount();
  });
});
