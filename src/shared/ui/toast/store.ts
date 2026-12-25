import { create } from 'zustand';

export type ToastType = 'success' | 'error' | 'info' | 'warning';

const MAX_TOASTS = 3;
const MAX_TOAST_MESSAGE_LENGTH = 300;

function truncateToastMessage(message: string): string {
  return message.length > MAX_TOAST_MESSAGE_LENGTH
    ? `${message.slice(0, MAX_TOAST_MESSAGE_LENGTH - 1)}…`
    : message;
}

/** Optional action button shown inside the toast (e.g. "Undo"). */
export interface ToastAction {
  label: string;
  onClick: () => void;
}

export interface Toast {
  id: string;
  key?: string;
  type: ToastType;
  message: string;
  duration?: number;
  action?: ToastAction;
  count?: number;
  updatedAt?: number;
}

function isProtectedToast(entry: Toast): boolean {
  return entry.type === 'error' || entry.type === 'warning' || entry.action !== undefined;
}

function evictOverflowToasts(items: Toast[]): Toast[] {
  if (items.length <= MAX_TOASTS) {
    return items;
  }
  const next = [...items];
  while (next.length > MAX_TOASTS) {
    const disposableIndex = next.findIndex((entry) => !isProtectedToast(entry));
    next.splice(disposableIndex >= 0 ? disposableIndex : 0, 1);
  }
  return next;
}

interface ToastState {
  toasts: Toast[];
  addToast: (
    type: ToastType,
    message: string,
    duration?: number,
    action?: ToastAction,
    key?: string,
  ) => string;
  removeToast: (id: string) => void;
}

export const useToastStore = create<ToastState>((set) => ({
  toasts: [],
  addToast: (type, rawMessage, duration = 3000, action, key) => {
    const message = truncateToastMessage(rawMessage);
    const now = Date.now();
    let targetId = '';
    set((state) => {
      if (key) {
        const existingIndex = state.toasts.findIndex((entry) => entry.key === key);
        if (existingIndex >= 0) {
          const existing = state.toasts[existingIndex]!;
          targetId = existing.id;
          const next = [...state.toasts];
          next[existingIndex] = {
            ...existing,
            type,
            message,
            duration,
            action,
            updatedAt: now,
          };
          return { toasts: next };
        }
      } else {
        const existingIndex = state.toasts.findIndex(
          (entry) => !entry.key && entry.type === type && entry.message === message,
        );
        if (existingIndex >= 0) {
          const existing = state.toasts[existingIndex]!;
          targetId = existing.id;
          const next = [...state.toasts];
          next[existingIndex] = {
            ...existing,
            duration,
            action: action ?? existing.action,
            count: (existing.count ?? 1) + 1,
            updatedAt: now,
          };
          return { toasts: next };
        }
      }

      const id = crypto.randomUUID();
      targetId = id;
      const next = evictOverflowToasts([
        ...state.toasts,
        { id, key, type, message, duration, action, count: 1, updatedAt: now },
      ]);
      return { toasts: next };
    });
    return targetId;
  },
  removeToast: (id) => set((state) => ({ toasts: state.toasts.filter((t) => t.id !== id) })),
}));

// Helper utility for simple usage
export const toast = {
  success: (msg: string, duration?: number) =>
    useToastStore.getState().addToast('success', msg, duration),
  error: (msg: string, duration?: number) =>
    useToastStore.getState().addToast('error', msg, duration),
  info: (msg: string, duration?: number) =>
    useToastStore.getState().addToast('info', msg, duration),
  warning: (msg: string, duration?: number) =>
    useToastStore.getState().addToast('warning', msg, duration),
  /** Update an existing toast with the same key in place, or create a new one. */
  upsert: (key: string, type: ToastType, msg: string, duration = 5000, action?: ToastAction) =>
    useToastStore.getState().addToast(type, msg, duration, action, key),
  /** Show a toast with an action button (e.g. undo). Pass Infinity to duration to keep it open. */
  withAction: (type: ToastType, msg: string, action: ToastAction, duration = 5000) =>
    useToastStore.getState().addToast(type, msg, duration, action),
};
