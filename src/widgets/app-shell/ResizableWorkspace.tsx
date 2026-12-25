import { ReactNode, useState, useEffect, useLayoutEffect, useRef } from 'react';
import { useAppStore } from '@/app/store';
import { useResponsive } from '@/shared/lib/hooks/useResponsive';
import { clampWorkspacePanelWidths } from './workspaceLayout';

interface ResizableWorkspaceProps {
  leftPanel: ReactNode;
  mainPanel: ReactNode;
  rightPanel: ReactNode;
}

export default function ResizableWorkspace({
  leftPanel,
  mainPanel,
  rightPanel,
}: ResizableWorkspaceProps) {
  const leftPanelWidth = useAppStore((state) => state.leftPanelWidth);
  const rightPanelWidth = useAppStore((state) => state.rightPanelWidth);
  const setPanelWidths = useAppStore((state) => state.setPanelWidths);
  const mobileActivePane = useAppStore((state) => state.mobileActivePane);
  const isPreviewOpen = useAppStore((state) => state.isPreviewOpen);

  // Resize State
  const [widths, setWidths] = useState({ left: leftPanelWidth, right: rightPanelWidth });
  const [isResizing, setIsResizing] = useState<'left' | 'right' | null>(null);
  const [containerWidth, setContainerWidth] = useState(0);
  const containerRef = useRef<HTMLDivElement>(null);

  // Mobile detection
  const { isMobile } = useResponsive();

  useLayoutEffect(() => {
    const element = containerRef.current;
    if (!element) {
      return;
    }

    const syncWidth = () => {
      const nextWidth = Math.round(element.getBoundingClientRect().width);
      setContainerWidth((current) => (current === nextWidth ? current : nextWidth));
    };

    syncWidth();
    window.addEventListener('resize', syncWidth);
    if (typeof ResizeObserver === 'undefined') {
      return () => window.removeEventListener('resize', syncWidth);
    }

    const observer = new ResizeObserver(syncWidth);
    observer.observe(element);
    return () => {
      observer.disconnect();
      window.removeEventListener('resize', syncWidth);
    };
  }, [isMobile]);

  const effectiveWidths = clampWorkspacePanelWidths(
    containerWidth,
    widths.left,
    widths.right,
    isPreviewOpen,
  );

  // Update local state when store changes
  useEffect(() => {
    setWidths({ left: leftPanelWidth, right: rightPanelWidth });
  }, [leftPanelWidth, rightPanelWidth]);

  // Ref for resize logic
  const widthsRef = useRef(widths);
  useEffect(() => {
    widthsRef.current = widths;
  }, [widths]);

  // Resize Handlers
  const handleMouseDown = (direction: 'left' | 'right') => {
    setIsResizing(direction);
  };

  useEffect(() => {
    if (!isResizing) return;
    if (isMobile) {
      setIsResizing(null);
      return;
    }

    const bodyStyle = document.body.style;
    const previousCursor = bodyStyle.cursor;
    const previousCursorPriority = bodyStyle.getPropertyPriority('cursor');
    const previousUserSelect = bodyStyle.userSelect;
    const previousUserSelectPriority = bodyStyle.getPropertyPriority('user-select');
    bodyStyle.cursor = 'col-resize';
    bodyStyle.userSelect = 'none';

    let bodyStylesRestored = false;
    const restoreBodyStyles = () => {
      if (bodyStylesRestored) return;
      bodyStylesRestored = true;
      if (bodyStyle.cursor === 'col-resize') {
        bodyStyle.setProperty('cursor', previousCursor, previousCursorPriority);
      }
      if (bodyStyle.userSelect === 'none') {
        bodyStyle.setProperty('user-select', previousUserSelect, previousUserSelectPriority);
      }
    };

    let gestureEnded = false;
    const handleMouseUp = () => {
      if (gestureEnded) return;
      gestureEnded = true;
      setPanelWidths(widthsRef.current.left, widthsRef.current.right);
      setIsResizing(null);
      restoreBodyStyles();
    };

    const handleMouseMove = (e: MouseEvent) => {
      if (!isResizing || !containerRef.current) return;

      const containerRect = containerRef.current.getBoundingClientRect();
      const minCategoryWidth = 220;
      const minPreviewWidth = 260; // Base min width when open
      const minMainWidth = 320;

      if (isResizing === 'left') {
        let newLeft = e.clientX - containerRect.left;
        if (newLeft < minCategoryWidth) newLeft = minCategoryWidth;
        // Limit max width for sidebar
        if (newLeft > 450) newLeft = 450;
        // Don't let it squish main content too much
        const rightWidth = isPreviewOpen ? widthsRef.current.right : 0;
        const maxLeft = containerRect.width - rightWidth - minMainWidth;
        if (newLeft > maxLeft) newLeft = maxLeft;

        setWidths((prev) => ({ ...prev, left: newLeft }));
      } else {
        // Dragging left edge of right panel
        let newRight = containerRect.right - e.clientX;
        if (newRight < minPreviewWidth) newRight = minPreviewWidth;

        const maxRight = containerRect.width - widthsRef.current.left - minMainWidth;
        if (newRight > maxRight) newRight = maxRight;

        setWidths((prev) => ({ ...prev, right: newRight }));
      }
    };

    window.addEventListener('mousemove', handleMouseMove);
    window.addEventListener('mouseup', handleMouseUp);
    window.addEventListener('blur', handleMouseUp);
    return () => {
      gestureEnded = true;
      window.removeEventListener('mousemove', handleMouseMove);
      window.removeEventListener('mouseup', handleMouseUp);
      window.removeEventListener('blur', handleMouseUp);
      restoreBodyStyles();
    };
  }, [isResizing, setPanelWidths, isPreviewOpen, isMobile]);

  // Mobile View: Stack Navigation
  if (isMobile) {
    return (
      <div className="w-full h-full relative overflow-hidden bg-base-100">
        <div
          className={`absolute inset-0 transition-transform duration-200 motion-reduce:transition-none ${mobileActivePane === 'sidebar' ? 'translate-x-0' : '-translate-x-full'}`}
        >
          {leftPanel}
        </div>
        <div
          className={`absolute inset-0 transition-transform duration-200 motion-reduce:transition-none ${mobileActivePane === 'grid' ? 'translate-x-0' : mobileActivePane === 'sidebar' ? 'translate-x-full' : '-translate-x-full'}`}
        >
          {mainPanel}
        </div>
        <div
          className={`absolute inset-0 transition-transform duration-200 motion-reduce:transition-none ${mobileActivePane === 'details' ? 'translate-x-0' : 'translate-x-full'}`}
        >
          {rightPanel}
        </div>
      </div>
    );
  }

  // Desktop View: 3-Pane Split
  return (
    <div
      data-testid="workspace-desktop"
      className="flex w-full h-full overflow-hidden"
      ref={containerRef}
    >
      {/* Left Panel */}
      <div
        data-testid="workspace-left"
        style={{ width: effectiveWidths.left }}
        className="h-full shrink-0 relative transition-[width] duration-0 ease-linear"
      >
        {leftPanel}
        <div
          data-testid="resize-handle-left"
          className={`absolute top-0 right-0 w-1 h-full cursor-col-resize hover:bg-primary/50 transition-colors z-10 hidden md:flex items-center justify-center group ${isResizing === 'left' ? 'bg-primary' : 'bg-transparent'}`}
          onMouseDown={() => handleMouseDown('left')}
        >
          <div className="h-8 w-1 rounded-full bg-base-content/10" />
        </div>
      </div>

      {/* Main Panel */}
      <div
        data-testid="workspace-main"
        className="flex-1 h-full min-w-0 bg-transparent z-0 relative"
      >
        {mainPanel}
      </div>

      {/* Right Panel */}
      <div
        data-testid="workspace-right"
        style={{ width: isPreviewOpen ? effectiveWidths.right : 0 }}
        className={`h-full shrink-0 relative transition-[width] duration-200 ease-in-out motion-reduce:transition-none ${!isPreviewOpen ? 'overflow-hidden border-none' : ''}`}
      >
        {/* Resize Handle only if open */}
        {isPreviewOpen && (
          <div
            data-testid="resize-handle-right"
            className={`absolute top-0 left-0 w-1 h-full cursor-col-resize hover:bg-primary/50 transition-colors z-10 hidden md:flex items-center justify-center group -ml-0.5 ${isResizing === 'right' ? 'bg-primary' : 'bg-transparent'}`}
            onMouseDown={() => handleMouseDown('right')}
          >
            <div className="h-8 w-1 rounded-full bg-base-content/10" />
          </div>
        )}
        {rightPanel}
      </div>
    </div>
  );
}
