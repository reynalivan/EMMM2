const MIN_CATEGORY_WIDTH = 180;
const MIN_PREVIEW_WIDTH = 220;
const MIN_MAIN_WIDTH = 280;

export function clampWorkspacePanelWidths(
  containerWidth: number,
  leftWidth: number,
  rightWidth: number,
  isPreviewOpen: boolean,
): { left: number; right: number } {
  if (!Number.isFinite(containerWidth) || containerWidth <= 0) {
    return { left: leftWidth, right: rightWidth };
  }

  const effectiveMinMain = Math.min(MIN_MAIN_WIDTH, Math.floor(containerWidth * 0.4));
  const sidebarBudget = Math.max(0, Math.floor(containerWidth - effectiveMinMain));

  if (!isPreviewOpen) {
    return {
      left: Math.min(
        leftWidth,
        Math.max(Math.min(MIN_CATEGORY_WIDTH, sidebarBudget), sidebarBudget),
      ),
      right: rightWidth,
    };
  }

  if (leftWidth + rightWidth <= sidebarBudget) {
    return { left: leftWidth, right: rightWidth };
  }

  const ratio = leftWidth + rightWidth > 0 ? sidebarBudget / (leftWidth + rightWidth) : 0.5;
  const clampedLeft = Math.max(
    Math.min(MIN_CATEGORY_WIDTH, Math.floor(sidebarBudget / 2)),
    Math.min(Math.round(leftWidth * ratio), sidebarBudget),
  );
  const clampedRight = Math.max(
    Math.min(MIN_PREVIEW_WIDTH, Math.max(0, sidebarBudget - clampedLeft)),
    Math.max(0, sidebarBudget - clampedLeft),
  );
  return {
    left: Math.min(clampedLeft, sidebarBudget),
    right: clampedRight,
  };
}
