interface WorkspacePanelSkeletonProps {
  variant:
    | 'grid'
    | 'grid-3d'
    | 'folder-list'
    | 'list'
    | 'preview'
    | 'collection-preview'
    | 'inbox'
    | 'settings';
}

export default function WorkspacePanelSkeleton({ variant }: WorkspacePanelSkeletonProps) {
  if (variant === 'preview') {
    return (
      <div className="w-full space-y-3 px-4 pb-5" aria-hidden="true">
        {/* PreviewHeader: toggle + title + menu + close */}
        <div className="flex items-center gap-2 border-b border-base-content/10 py-2.5">
          <div className="skeleton h-4 w-7 shrink-0 rounded-full bg-base-300/65" />
          <div className="skeleton h-4 flex-1 rounded bg-base-300/70" />
          <div className="skeleton h-6 w-6 shrink-0 rounded-full bg-base-300/50" />
          <div className="skeleton h-6 w-6 shrink-0 rounded-full bg-base-300/50" />
        </div>

        {/* Preview gallery square image */}
        <div className="relative">
          <div className="skeleton aspect-square w-full rounded-lg bg-base-300/70" />
          <div className="skeleton absolute left-2 top-2 h-6 w-20 rounded-full bg-base-100/45" />
          <div className="skeleton absolute bottom-2 left-2 h-7 w-20 rounded-full bg-base-100/45" />
          <div className="skeleton absolute bottom-2 right-2 h-7 w-7 rounded-full bg-base-100/45" />
        </div>

        {/* Action row: Auto selector + Mod Info button */}
        <div className="grid grid-cols-2 gap-2">
          <div className="skeleton h-9 rounded-lg bg-base-300/60" />
          <div className="skeleton h-9 rounded-lg bg-base-300/55" />
        </div>

        {/* Mod Health section */}
        <div className="space-y-2 border-t border-base-content/8 pt-3">
          <div className="flex items-center justify-between">
            <div className="skeleton h-3.5 w-24 rounded bg-base-300/65" />
            <div className="flex items-center gap-1.5">
              <div className="skeleton h-5 w-5 rounded bg-base-300/45" />
              <div className="skeleton h-5 w-5 rounded bg-base-300/45" />
              <div className="skeleton h-5 w-5 rounded bg-base-300/45" />
            </div>
          </div>
          <div className="skeleton h-10 w-full rounded-lg bg-base-300/55" />
          <div className="skeleton h-8 w-full rounded-lg bg-base-300/45" />
        </div>

        {/* Keybinds section */}
        <div className="space-y-2 border-t border-base-content/8 pt-3">
          <div className="flex items-center justify-between">
            <div className="skeleton h-3.5 w-20 rounded bg-base-300/65" />
            <div className="skeleton h-4 w-10 rounded bg-base-300/50" />
          </div>
          <div className="space-y-2 rounded-xl border border-base-content/8 bg-base-200/35 p-3">
            <div className="flex items-center justify-between">
              <div className="skeleton h-3 w-16 rounded bg-base-300/65" />
              <div className="skeleton h-3 w-14 rounded bg-base-300/45" />
            </div>
            {[0, 1, 2].map((index) => (
              <div key={index} className="flex items-center justify-between py-0.5">
                <div className="skeleton h-3 w-20 rounded bg-base-300/55" />
                <div className="skeleton h-5 w-6 rounded-md bg-base-300/60" />
              </div>
            ))}
          </div>
        </div>
      </div>
    );
  }

  if (variant === 'collection-preview') {
    return (
      <div className="w-full space-y-4 p-4" aria-hidden="true">
        <div className="flex items-center justify-between gap-3 border-b border-base-content/8 pb-3">
          <div className="space-y-1.5">
            <div className="skeleton h-4 w-32 rounded bg-base-300/70" />
            <div className="skeleton h-3 w-16 rounded bg-base-300/50" />
          </div>
          <div className="flex items-center gap-2">
            <div className="skeleton h-7 w-24 rounded-lg bg-base-300/55" />
            <div className="skeleton h-7 w-16 rounded-lg bg-base-300/55" />
          </div>
        </div>
        {[0, 1, 2].map((groupIndex) => (
          <div
            key={groupIndex}
            className="space-y-2 rounded-xl border border-base-content/8 bg-base-200/35 p-3"
          >
            <div className="flex items-center justify-between">
              <div className="skeleton h-3.5 w-24 rounded bg-base-300/65" />
              <div className="skeleton h-3 w-12 rounded bg-base-300/50" />
            </div>
            {[0, 1].map((rowIndex) => (
              <div key={rowIndex} className="flex items-center gap-3 pt-1">
                <div className="skeleton h-9 w-9 shrink-0 rounded-lg bg-base-300/65" />
                <div className="min-w-0 flex-1 space-y-1.5">
                  <div className="skeleton h-3 w-2/5 rounded bg-base-300/65" />
                  <div className="skeleton h-2.5 w-3/5 rounded bg-base-300/45" />
                </div>
                <div className="skeleton h-5 w-20 shrink-0 rounded-full bg-base-300/50" />
              </div>
            ))}
          </div>
        ))}
      </div>
    );
  }

  if (variant === 'settings') {
    return (
      <div
        className="mx-auto flex h-full w-full max-w-6xl gap-6 px-4 pb-8 pt-[calc(var(--workspace-topbar-height)+1.25rem)] sm:px-6"
        aria-hidden="true"
      >
        <div className="hidden w-56 shrink-0 space-y-2 md:block">
          <div className="skeleton h-8 w-full rounded-lg bg-base-300/60" />
          <div className="space-y-1 pt-2">
            {Array.from({ length: 7 }, (_, index) => (
              <div key={index} className="skeleton h-9 w-full rounded-lg bg-base-300/50" />
            ))}
          </div>
        </div>
        <div className="min-w-0 flex-1 space-y-4">
          <div className="space-y-2">
            <div className="skeleton h-6 w-40 rounded-lg bg-base-300/70" />
            <div className="skeleton h-3.5 w-72 rounded bg-base-300/50" />
          </div>
          {[0, 1, 2].map((cardIndex) => (
            <div
              key={cardIndex}
              className="space-y-3 rounded-xl border border-base-content/8 bg-base-200/40 p-4"
            >
              <div className="skeleton h-4 w-36 rounded bg-base-300/65" />
              <div className="skeleton h-10 w-full rounded-lg bg-base-300/50" />
              <div className="skeleton h-10 w-full rounded-lg bg-base-300/45" />
            </div>
          ))}
        </div>
      </div>
    );
  }

  if (variant === 'inbox') {
    return (
      <div className="mx-auto w-full max-w-6xl space-y-3" aria-hidden="true">
        {Array.from({ length: 5 }, (_, index) => (
          <div key={index} className="workspace-surface flex items-center gap-4 p-4">
            <div className="skeleton h-5 w-5 rounded bg-base-300/70" />
            <div className="skeleton h-11 w-11 rounded-lg bg-base-300/70" />
            <div className="min-w-0 flex-1 space-y-2">
              <div className="skeleton h-3 w-2/5 bg-base-300/70" />
              <div className="skeleton h-2.5 w-4/5 bg-base-300/55" />
            </div>
          </div>
        ))}
      </div>
    );
  }

  if (variant === 'list') {
    return (
      <div className="w-full space-y-1 px-2 py-2" aria-hidden="true">
        <div className="flex items-center gap-2 px-2 pb-1">
          <div className="skeleton h-3 w-12 rounded bg-base-300/60" />
          <div className="skeleton h-3 w-5 rounded bg-base-300/45" />
        </div>
        {Array.from({ length: 10 }, (_, index) => (
          <div
            key={index}
            className="flex items-center gap-3 rounded-lg border border-transparent px-2 py-1.5"
          >
            <div className="skeleton h-10 w-10 shrink-0 rounded-lg bg-base-300/70" />
            <div className="min-w-0 flex-1 space-y-1.5">
              <div className="skeleton h-3.5 w-3/5 rounded bg-base-300/70" />
              <div className="skeleton h-2.5 w-12 rounded bg-base-300/45" />
            </div>
            <div className="skeleton h-3.5 w-7 shrink-0 rounded bg-base-300/55" />
          </div>
        ))}
      </div>
    );
  }

  if (variant === 'folder-list') {
    return (
      <div className="w-full space-y-1 px-4 pt-[var(--folder-grid-content-gap)]" aria-hidden="true">
        {Array.from({ length: 10 }, (_, index) => (
          <div
            key={index}
            className="flex h-[52px] items-center gap-3 rounded-lg border border-base-content/5 bg-base-200/60 px-3"
          >
            <div className="skeleton h-8 w-8 shrink-0 rounded-md bg-base-300/70" />
            <div className="min-w-0 flex-1 space-y-1.5">
              <div className="skeleton h-3.5 w-2/5 bg-base-300/70" />
              <div className="skeleton h-2.5 w-1/4 bg-base-300/50" />
            </div>
            <div className="skeleton h-5 w-9 shrink-0 rounded-full bg-base-300/65" />
          </div>
        ))}
      </div>
    );
  }

  const minCardWidth = variant === 'grid-3d' ? '240px' : '180px';

  return (
    <div
      className="grid w-full gap-3 px-4 pt-[var(--folder-grid-content-gap)]"
      style={{ gridTemplateColumns: `repeat(auto-fill, minmax(${minCardWidth}, 1fr))` }}
      aria-hidden="true"
    >
      {Array.from({ length: 8 }, (_, index) => (
        <div
          key={index}
          className="overflow-hidden rounded-xl border border-base-content/5 bg-base-200"
        >
          <div className="skeleton aspect-[4/5] w-full rounded-none bg-base-300/70" />
          <div className="flex h-[76px] flex-col justify-between bg-base-300/75 px-3 py-2.5">
            <div className="skeleton h-3.5 w-3/4 rounded bg-base-100/40" />
            <div className="flex items-center gap-2">
              <div className="skeleton h-4 w-7 shrink-0 rounded-full bg-base-100/35" />
              <div className="skeleton h-2.5 w-12 rounded bg-base-100/25" />
            </div>
          </div>
        </div>
      ))}
    </div>
  );
}
