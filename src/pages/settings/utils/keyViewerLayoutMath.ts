import type {
  KeyViewerAspectRatio,
  KeyViewerOverlayPosition,
  KeyViewerOverlayTheme,
} from '@/shared/api/tauri/bindings.gen';

export const KEYVIEWER_THEME_PREVIEW_STYLES: Record<
  KeyViewerOverlayTheme,
  { bgRgb: string; textColor: string; titleColor: string; borderColor: string }
> = {
  dark_glass: {
    bgRgb: '15, 23, 42',
    textColor: 'rgba(248, 250, 252, 0.88)',
    titleColor: '#38bdf8',
    borderColor: 'rgba(148, 163, 184, 0.55)',
  },
  light_glass: {
    bgRgb: '248, 250, 252',
    textColor: 'rgba(15, 23, 42, 0.88)',
    titleColor: '#0369a1',
    borderColor: 'rgba(15, 23, 42, 0.35)',
  },
  amber_contrast: {
    bgRgb: '24, 18, 6',
    textColor: 'rgba(254, 243, 199, 0.94)',
    titleColor: '#fbbf24',
    borderColor: 'rgba(251, 191, 36, 0.7)',
  },
};

const ASPECT_COMPENSATION: Record<KeyViewerAspectRatio, number> = {
  standard_16x9: 1,
  ultrawide_21x9: 16 / 9 / (21 / 9),
  compact_16x10: 16 / 9 / (16 / 10),
};

export function clampPercent(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

export function computePreviewBoxPercent(layout: {
  position: KeyViewerOverlayPosition;
  aspectRatio: KeyViewerAspectRatio;
  widthPct: number;
  offsetXPct: number;
  offsetYPct: number;
}) {
  const PANEL_HEIGHT = 0.68;
  const SAFE_BOUND = 0.98;
  const BASE_MARGIN_X = 0.96;
  const BASE_MARGIN_Y = 0.92;

  const rawWidth = clampPercent(layout.widthPct, 15, 40) * 0.02;
  const panelWidth = clampPercent(rawWidth * ASPECT_COMPENSATION[layout.aspectRatio], 0.18, 1.2);

  let baseLeft = -BASE_MARGIN_X;
  let baseTop = BASE_MARGIN_Y;
  if (layout.position === 'top_right' || layout.position === 'bottom_right') {
    baseLeft = BASE_MARGIN_X - panelWidth;
  }
  if (layout.position === 'bottom_left' || layout.position === 'bottom_right') {
    baseTop = -BASE_MARGIN_Y + PANEL_HEIGHT;
  }

  const dx = clampPercent(layout.offsetXPct, -40, 40) * 0.01;
  const dy = clampPercent(layout.offsetYPct, -40, 40) * 0.01;

  const left = clampPercent(baseLeft + dx, -SAFE_BOUND, SAFE_BOUND - panelWidth);
  const bottom = clampPercent(baseTop - PANEL_HEIGHT + dy, -SAFE_BOUND, SAFE_BOUND - PANEL_HEIGHT);
  const top = clampPercent(bottom + PANEL_HEIGHT, bottom + 0.01, SAFE_BOUND);

  return {
    leftPct: ((left + 1) / 2) * 100,
    topPct: ((1 - top) / 2) * 100,
    widthPct: (panelWidth / 2) * 100,
    heightPct: (PANEL_HEIGHT / 2) * 100,
  };
}

export function computeStatusBannerPercent(layout: {
  position: KeyViewerOverlayPosition;
  aspectRatio: KeyViewerAspectRatio;
  widthPct: number;
  offsetXPct: number;
  offsetYPct: number;
}) {
  const box = computePreviewBoxPercent(layout);
  const pLeft = (box.leftPct / 100) * 2 - 1;
  const pRight = ((box.leftPct + box.widthPct) / 100) * 2 - 1;
  const pTop = 1 - (box.topPct / 100) * 2;
  const pBottom = 1 - ((box.topPct + box.heightPct) / 100) * 2;

  const candidates = [
    { left: -0.96, top: 0.92, right: -0.3, bottom: 0.46 },
    { left: 0.3, top: 0.92, right: 0.96, bottom: 0.46 },
    { left: -0.96, top: -0.24, right: -0.3, bottom: -0.7 },
    { left: 0.3, top: -0.24, right: 0.96, bottom: -0.7 },
  ];
  const chosen =
    candidates.find(
      (c) => !(c.left < pRight && c.right > pLeft && c.bottom < pTop && c.top > pBottom),
    ) ?? candidates[1]!;

  return {
    leftPct: ((chosen.left + 1) / 2) * 100,
    topPct: ((1 - chosen.top) / 2) * 100,
    widthPct: ((chosen.right - chosen.left) / 2) * 100,
    heightPct: ((chosen.top - chosen.bottom) / 2) * 100,
  };
}
