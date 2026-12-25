import { useTranslation } from 'react-i18next';
import { useAppStore } from '@/app/store';
import type { AppShellView } from '@/widgets/app-shell';
import WorkspacePanelSkeleton from '@/shared/ui/components/ui/WorkspacePanelSkeleton';

export type WorkspaceFallbackView = AppShellView | 'mods-sidebar' | 'mods-grid' | 'mods-preview';

interface WorkspaceContentFallbackProps {
  view?: WorkspaceFallbackView;
}

function ModsSidebarFallback() {
  return (
    <div className="flex h-full w-full flex-col border-r border-base-content/5 bg-base-100/50 pt-[var(--workspace-topbar-height)]">
      <div className="flex min-h-14 shrink-0 items-center justify-between gap-2 border-b border-base-content/8 bg-base-100 px-2.5 py-2">
        <div className="skeleton h-7 w-7 rounded-lg bg-base-300/60" />
        <div className="flex items-center gap-1.5">
          <div className="skeleton h-7 w-7 rounded-lg bg-base-300/50" />
          <div className="skeleton h-7 w-7 rounded-lg bg-base-300/50" />
          <div className="skeleton h-7 w-7 rounded-lg bg-base-300/50" />
        </div>
      </div>
      <div className="min-h-0 flex-1 overflow-hidden">
        <WorkspacePanelSkeleton variant="list" />
      </div>
    </div>
  );
}

function ModsGridFallback({ gridVariant }: { gridVariant: 'grid' | 'grid-3d' | 'folder-list' }) {
  return (
    <div className="flex h-full min-w-0 flex-1 flex-col overflow-hidden bg-base-100 pt-[var(--workspace-topbar-height)]">
      <div className="flex min-h-14 shrink-0 items-center justify-between gap-3 border-b border-base-content/8 bg-base-100 px-4 py-2">
        <div className="skeleton h-6 w-32 rounded-lg bg-base-300/65" />
        <div className="flex items-center gap-2">
          <div className="skeleton h-7 w-7 rounded-lg bg-base-300/50" />
          <div className="skeleton h-7 w-20 rounded-lg bg-base-300/55" />
          <div className="skeleton h-7 w-24 rounded-lg bg-base-300/55" />
          <div className="skeleton h-7 w-7 rounded-lg bg-base-300/50" />
        </div>
      </div>
      <div className="min-h-0 flex-1 overflow-hidden">
        <WorkspacePanelSkeleton variant={gridVariant} />
      </div>
    </div>
  );
}

function ModsPreviewFallback() {
  return (
    <div className="h-full w-full overflow-hidden border-l border-base-content/5 bg-base-100/85 pt-[var(--workspace-topbar-height)]">
      <WorkspacePanelSkeleton variant="preview" />
    </div>
  );
}

export function WorkspaceContentFallback({ view = 'dashboard' }: WorkspaceContentFallbackProps) {
  const { t } = useTranslation(['layout']);
  const leftPanelWidth = useAppStore((state) => state.leftPanelWidth);
  const rightPanelWidth = useAppStore((state) => state.rightPanelWidth);
  const isPreviewOpen = useAppStore((state) => state.isPreviewOpen);
  const viewMode = useAppStore((state) => state.viewMode);
  const gridVariant =
    viewMode === 'list' ? 'folder-list' : viewMode === 'cards3d' ? 'grid-3d' : 'grid';

  if (view === 'mods-sidebar') {
    return (
      <div
        className="h-full w-full overflow-hidden"
        aria-busy="true"
        aria-label={t('layout:fallback.loading_mods_workspace', 'Loading mods workspace')}
      >
        <ModsSidebarFallback />
      </div>
    );
  }

  if (view === 'mods-grid') {
    return (
      <div
        className="h-full w-full overflow-hidden"
        aria-busy="true"
        aria-label={t('layout:fallback.loading_mods_workspace', 'Loading mods workspace')}
      >
        <ModsGridFallback gridVariant={gridVariant} />
      </div>
    );
  }

  if (view === 'mods-preview') {
    return (
      <div
        className="h-full w-full overflow-hidden"
        aria-busy="true"
        aria-label={t('layout:fallback.loading_mods_workspace', 'Loading mods workspace')}
      >
        <ModsPreviewFallback />
      </div>
    );
  }

  if (view === 'mods') {
    return (
      <div
        className="flex h-full overflow-hidden bg-base-100"
        aria-busy="true"
        aria-label={t('layout:fallback.loading_mods_workspace', 'Loading mods workspace')}
      >
        <div className="hidden h-full shrink-0 md:block" style={{ width: `${leftPanelWidth}px` }}>
          <ModsSidebarFallback />
        </div>
        <ModsGridFallback gridVariant={gridVariant} />
        {isPreviewOpen && (
          <div
            className="hidden h-full shrink-0 lg:block"
            style={{ width: `${rightPanelWidth}px` }}
          >
            <ModsPreviewFallback />
          </div>
        )}
      </div>
    );
  }

  if (view === 'settings') {
    return (
      <div
        className="h-full overflow-hidden bg-base-100"
        aria-busy="true"
        aria-label={t('layout:fallback.loading_view', 'Loading view')}
      >
        <WorkspacePanelSkeleton variant="settings" />
      </div>
    );
  }

  if (view === 'collections') {
    return (
      <div
        className="h-full overflow-hidden bg-base-100 p-6 pt-[calc(var(--workspace-topbar-height)+1.5rem)]"
        aria-busy="true"
        aria-label={t('layout:fallback.loading_view', 'Loading view')}
      >
        <div className="mx-auto max-w-7xl space-y-5">
          <div className="flex items-center justify-between gap-4">
            <div className="skeleton h-5 w-48 rounded bg-base-300/60" />
            <div className="flex items-center gap-2">
              <div className="skeleton h-8 w-24 rounded-lg bg-base-300/55" />
              <div className="skeleton h-8 w-36 rounded-lg bg-base-300/65" />
            </div>
          </div>
          <div className="grid grid-cols-1 gap-5 lg:grid-cols-[minmax(0,1.4fr)_minmax(20rem,0.9fr)]">
            <div className="space-y-2 rounded-xl border border-base-content/8 bg-base-200/35 p-4">
              {[0, 1, 2, 3].map((index) => (
                <div key={index} className="skeleton h-12 w-full rounded-lg bg-base-300/55" />
              ))}
            </div>
            <div className="rounded-xl border border-base-content/8 bg-base-200/35">
              <WorkspacePanelSkeleton variant="collection-preview" />
            </div>
          </div>
        </div>
      </div>
    );
  }

  if (view === 'discover') {
    return (
      <div
        className="flex h-full overflow-hidden bg-base-100"
        aria-busy="true"
        aria-label={t('layout:fallback.loading_view', 'Loading view')}
      >
        <div className="hidden w-60 shrink-0 space-y-2 border-r border-base-content/8 p-3 md:block">
          <div className="skeleton h-8 w-full rounded-lg bg-base-300/60" />
          {[0, 1, 2, 3, 4].map((index) => (
            <div key={index} className="skeleton h-8 w-full rounded-lg bg-base-300/45" />
          ))}
        </div>
        <div className="min-w-0 flex-1 space-y-4 overflow-hidden p-4">
          <div className="flex items-center justify-between gap-3">
            <div className="skeleton h-8 w-64 rounded-lg bg-base-300/60" />
            <div className="skeleton h-8 w-28 rounded-lg bg-base-300/50" />
          </div>
          <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-3">
            {Array.from({ length: 6 }, (_, index) => (
              <div
                key={index}
                className="overflow-hidden rounded-xl border border-base-content/8 bg-base-200/50"
              >
                <div className="skeleton aspect-video w-full rounded-none bg-base-300/65" />
                <div className="space-y-2 p-3">
                  <div className="skeleton h-3.5 w-3/4 rounded bg-base-300/65" />
                  <div className="skeleton h-3 w-1/2 rounded bg-base-300/45" />
                </div>
              </div>
            ))}
          </div>
        </div>
      </div>
    );
  }

  if (view === 'browser') {
    return (
      <div
        className="flex h-full flex-col overflow-hidden bg-base-100"
        aria-busy="true"
        aria-label={t('layout:fallback.loading_view', 'Loading view')}
      >
        <div className="flex items-center gap-2 border-b border-base-content/8 px-3 py-2">
          <div className="skeleton h-7 w-7 rounded-md bg-base-300/55" />
          <div className="skeleton h-7 w-7 rounded-md bg-base-300/55" />
          <div className="skeleton h-8 flex-1 rounded-lg bg-base-300/60" />
          <div className="skeleton h-7 w-7 rounded-md bg-base-300/55" />
        </div>
        <div className="flex-1 p-4">
          <div className="skeleton h-full w-full rounded-xl bg-base-200/60" />
        </div>
      </div>
    );
  }

  // AppShell already applies pt-[var(--workspace-topbar-height)] for history.
  const hasShellTopInset = view === 'history';

  return (
    <div
      className={
        hasShellTopInset
          ? 'h-full overflow-hidden bg-base-100 p-6'
          : 'h-full overflow-hidden bg-base-100 p-6 pt-[calc(var(--workspace-topbar-height)+1.5rem)]'
      }
      aria-busy="true"
      aria-label={t('layout:fallback.loading_view', 'Loading view')}
    >
      <div className="mx-auto max-w-6xl space-y-5">
        <div className="flex items-center justify-between gap-4">
          <div className="skeleton h-7 w-48 rounded-lg bg-base-300/65" />
          <div className="skeleton h-8 w-28 rounded-lg bg-base-300/55" />
        </div>
        <div className="space-y-2.5">
          {[0, 1, 2, 3, 4].map((index) => (
            <div key={index} className="skeleton h-14 w-full rounded-xl bg-base-200/70" />
          ))}
        </div>
      </div>
    </div>
  );
}
