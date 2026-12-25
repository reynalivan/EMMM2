import { vi, describe, it, expect, beforeEach } from 'vitest';
import { useToastStore, toast } from '@/shared/ui/toast';

describe('useToastStore', () => {
  beforeEach(() => {
    // Clear state before each test
    useToastStore.setState({ toasts: [] });
    vi.restoreAllMocks();
  });

  it('addToast should add a toast to the store with default duration', () => {
    const id = toast.success('Upload complete');
    const state = useToastStore.getState();
    expect(state.toasts.length).toBe(1);
    expect(state.toasts[0].id).toBe(id);
    expect(state.toasts[0].message).toBe('Upload complete');
    expect(state.toasts[0].type).toBe('success');
    expect(state.toasts[0].duration).toBe(3000); // default
  });

  it('should give every toast a distinct id', () => {
    const ids = ['a', 'b', 'c', 'd', 'e'].map((msg) => toast.info(msg));
    expect(new Set(ids).size).toBe(ids.length);
    expect(new Set(useToastStore.getState().toasts.map((t) => t.id)).size).toBe(3);
  });

  it('withAction should attach the action button and its longer default duration', () => {
    const onClick = vi.fn();
    toast.withAction('info', 'Mod disabled', { label: 'Undo', onClick });

    const [entry] = useToastStore.getState().toasts;
    expect(entry.duration).toBe(5000);
    expect(entry.action?.label).toBe('Undo');
    entry.action?.onClick();
    expect(onClick).toHaveBeenCalledOnce();
  });

  it('removeToast should remove a toast by id', () => {
    const id = toast.info('Updating...');
    expect(useToastStore.getState().toasts.length).toBe(1);

    useToastStore.getState().removeToast(id);
    expect(useToastStore.getState().toasts.length).toBe(0);
  });

  it('keeps only the three most recent toasts', () => {
    for (let i = 0; i < 15; i++) {
      toast.error(`Error ${i}`);
    }

    const state = useToastStore.getState();
    expect(state.toasts).toHaveLength(3);
    expect(state.toasts.map(({ message }) => message)).toEqual([
      'Error 12',
      'Error 13',
      'Error 14',
    ]);
  });

  it('deduplicates identical toasts and increments count', () => {
    const firstId = toast.warning('Watcher hiccup');
    const secondId = toast.warning('Watcher hiccup');
    const thirdId = toast.warning('Watcher hiccup');

    const { toasts } = useToastStore.getState();
    expect(secondId).toBe(firstId);
    expect(thirdId).toBe(firstId);
    expect(toasts).toHaveLength(1);
    expect(toasts[0]?.count).toBe(3);
  });

  it('updates keyed toasts in place without creating duplicates', () => {
    const firstId = toast.upsert('ext-change', 'info', '1 mod changed', 5000);
    const secondId = toast.upsert('ext-change', 'info', '3 mods changed', 5000);

    const { toasts } = useToastStore.getState();
    expect(secondId).toBe(firstId);
    expect(toasts).toHaveLength(1);
    expect(toasts[0]?.message).toBe('3 mods changed');
  });

  it('evicts disposable info toasts before protected error or action toasts', () => {
    toast.error('Critical failure');
    toast.info('Info A');
    toast.info('Info B');
    toast.info('Info C');

    const messages = useToastStore.getState().toasts.map((entry) => entry.message);
    expect(messages).toContain('Critical failure');
    expect(messages).not.toContain('Info A');
    expect(messages).toContain('Info C');
  });
});
