import { create } from 'zustand';

export type TaskCenterItemKind =
  'cover-gen' | 'resource-dedupe' | 'texopt' | 'import' | 'scan' | 'update' | 'other';

export type TaskCenterItemStatus = 'running' | 'done' | 'error' | 'cancelled';

export interface TaskCenterItem {
  id: string;
  kind: TaskCenterItemKind;
  label: string;
  status: TaskCenterItemStatus;
  detail?: string;
  progressCurrent?: number;
  progressTotal?: number;
  cancellable?: boolean;
  onCancel?: () => void;
  updatedAt: number;
}

interface TaskCenterState {
  tasks: TaskCenterItem[];
  upsertTask: (task: Omit<TaskCenterItem, 'updatedAt'> & { updatedAt?: number }) => void;
  updateTask: (id: string, patch: Partial<Omit<TaskCenterItem, 'id'>>) => void;
  removeTask: (id: string) => void;
  clearFinished: () => void;
}

const MAX_RETAINED_TASKS = 40;

export const useTaskCenterStore = create<TaskCenterState>((set) => ({
  tasks: [],
  upsertTask: (task) =>
    set((state) => {
      const next: TaskCenterItem = {
        ...task,
        updatedAt: task.updatedAt ?? Date.now(),
      };
      const existingIndex = state.tasks.findIndex((item) => item.id === next.id);
      if (existingIndex === -1) {
        return { tasks: [next, ...state.tasks].slice(0, MAX_RETAINED_TASKS) };
      }
      const updated = state.tasks.map((item) =>
        item.id === next.id ? { ...item, ...next } : item,
      );
      return { tasks: updated };
    }),
  updateTask: (id, patch) =>
    set((state) => ({
      tasks: state.tasks.map((item) =>
        item.id === id ? { ...item, ...patch, updatedAt: patch.updatedAt ?? Date.now() } : item,
      ),
    })),
  removeTask: (id) =>
    set((state) => ({
      tasks: state.tasks.filter((item) => item.id !== id),
    })),
  clearFinished: () =>
    set((state) => ({
      tasks: state.tasks.filter((item) => item.status === 'running'),
    })),
}));
