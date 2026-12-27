import type { Bounds3 } from './meshMath';

/** Canonical anime face width (meters) matching medium ~1.6m avatars. */
export const CANONICAL_FACE_WIDTH_W = 0.145;
export const MIN_FACE_WIDTH_W = 0.095;
export const MAX_FACE_WIDTH_W = 0.21;

export interface HeadAnchorLike {
  neck_center: readonly [number, number, number];
  neck_radius: number;
  head_center: readonly [number, number, number];
  crown_y: number;
  face_width_w: number;
  has_built_in_face: boolean;
  source: 'blend_bone' | 'body_neck_loop' | 'cavity_silhouette';
  confidence: number;
}

export interface HeadFrame {
  faceWidthW: number;
  faceHeight: number;
  faceCenter: readonly [number, number, number];
  faceTopO: readonly [number, number, number];
  skullCenter: readonly [number, number, number];
  skullRadii: readonly [number, number, number];
}

export interface EstimateFaceWidthParams {
  cavityWidthX?: number | null;
  neckRingRadius?: number | null;
  anatHeight?: number | null;
}

export interface EstimateHeadFrameParams extends EstimateFaceWidthParams {
  neckY: number;
  centerX: number;
  centerZ: number;
  crownY?: number | null;
  faceTopO?: readonly [number, number, number] | null;
  faceCenterZ?: number | null;
}

function clampFaceWidth(value: number): number {
  return Math.max(MIN_FACE_WIDTH_W, Math.min(MAX_FACE_WIDTH_W, value));
}

function isPositiveFinite(value: number | null | undefined): value is number {
  return typeof value === 'number' && Number.isFinite(value) && value > 0;
}

/**
 * Estimates canonical face width `W` (meters) using HairDeck priority:
 * 1. Measured inner temple cavity width (`cavityWidthX`)
 * 2. Neck ring radius (`neckRingRadius * 3.1`)
 * 3. Anatomical character height (`0.132 * anatHeight`)
 * Clamped to `[0.095, 0.21]`.
 */
export function estimateFaceWidthW(params: EstimateFaceWidthParams): number {
  if (isPositiveFinite(params.cavityWidthX) && params.cavityWidthX > 0.04) {
    return clampFaceWidth(params.cavityWidthX);
  }
  if (isPositiveFinite(params.neckRingRadius) && params.neckRingRadius > 0.01) {
    return clampFaceWidth(params.neckRingRadius * 3.1);
  }
  if (isPositiveFinite(params.anatHeight) && params.anatHeight > 0.2) {
    return clampFaceWidth(0.132 * params.anatHeight);
  }
  return CANONICAL_FACE_WIDTH_W;
}

/**
 * Builds the canonical face-width normalized `HeadFrame` with calibrated HairDeck
 * `head_proxy.py` skull ellipsoid:
 * - `radii = (0.405 * W, 0.50 * W, 0.50 * W)`
 * - `faceCenter.y = faceTopO.y - 0.547 * W`
 * - `skullCenter = (faceCenter.x, faceCenter.y + 0.10 * W, faceCenter.z - 0.20 * W)`
 */
export function estimateHeadFrame(params: EstimateHeadFrameParams): HeadFrame {
  const faceWidthW = estimateFaceWidthW(params);
  const faceHeight = faceWidthW * 1.094;

  const hasExplicitTopO = params.faceTopO !== null && params.faceTopO !== undefined;
  const topOX = hasExplicitTopO ? params.faceTopO![0] : params.centerX;
  const topOY = hasExplicitTopO
    ? params.faceTopO![1]
    : typeof params.crownY === 'number' && Number.isFinite(params.crownY)
      ? params.crownY - 0.053 * faceWidthW
      : params.neckY + 1.45 * faceWidthW;
  const faceCenterZ =
    typeof params.faceCenterZ === 'number' && Number.isFinite(params.faceCenterZ)
      ? params.faceCenterZ
      : hasExplicitTopO
        ? params.faceTopO![2]
        : params.centerZ + 0.2 * faceWidthW;
  const topOZ = hasExplicitTopO ? params.faceTopO![2] : faceCenterZ;

  const faceTopO: readonly [number, number, number] = [topOX, topOY, topOZ];
  const faceCenterY = topOY - 0.547 * faceWidthW;
  const faceCenter: readonly [number, number, number] = [topOX, faceCenterY, faceCenterZ];

  const skullCenter: readonly [number, number, number] = [
    faceCenter[0],
    faceCenter[1] + 0.1 * faceWidthW,
    faceCenter[2] - 0.2 * faceWidthW,
  ];
  const skullRadii: readonly [number, number, number] = [
    0.405 * faceWidthW,
    0.5 * faceWidthW,
    0.5 * faceWidthW,
  ];

  return {
    faceWidthW,
    faceHeight,
    faceCenter,
    faceTopO,
    skullCenter,
    skullRadii,
  };
}

/**
 * Constructs the canonical `HeadFrame` directly from Rust's validated `HeadAnchor`
 * (optionally refined by the placed face bounding box), eliminating unguarded raw-AABB
 * crown drift on tall-hat mods and unifying skull proxy, portrait crop, and head-turn pivot.
 */
export function estimateHeadFrameFromAnchor(
  anchor: HeadAnchorLike,
  placedFaceBounds?: Bounds3 | null,
): HeadFrame {
  const faceTopO: readonly [number, number, number] | null = placedFaceBounds
    ? [
        (placedFaceBounds.minX + placedFaceBounds.maxX) * 0.5,
        placedFaceBounds.maxY,
        (placedFaceBounds.minZ + placedFaceBounds.maxZ) * 0.5,
      ]
    : null;
  return estimateHeadFrame({
    cavityWidthX:
      placedFaceBounds && placedFaceBounds.maxX - placedFaceBounds.minX > 0.05
        ? placedFaceBounds.maxX - placedFaceBounds.minX
        : anchor.face_width_w,
    neckRingRadius: anchor.neck_radius,
    neckY: anchor.neck_center[1],
    centerX: anchor.neck_center[0],
    centerZ: anchor.neck_center[2],
    crownY: anchor.crown_y,
    faceTopO,
    faceCenterZ: placedFaceBounds
      ? (placedFaceBounds.minZ + placedFaceBounds.maxZ) * 0.5
      : anchor.head_center[2],
  });
}

/**
 * Returns true when point `(px, py, pz)` lies inside the calibrated skull ellipsoid
 * expanded by `marginW * frame.faceWidthW` along each axis.
 */
export function isInsideSkullEllipsoid(
  px: number,
  py: number,
  pz: number,
  frame: HeadFrame,
  marginW = 0,
): boolean {
  const pad = marginW * frame.faceWidthW;
  const rx = frame.skullRadii[0] + pad;
  const ry = frame.skullRadii[1] + pad;
  const rz = frame.skullRadii[2] + pad;
  if (rx <= 0 || ry <= 0 || rz <= 0) return false;

  const dx = (px - frame.skullCenter[0]) / rx;
  const dy = (py - frame.skullCenter[1]) / ry;
  const dz = (pz - frame.skullCenter[2]) / rz;
  return dx * dx + dy * dy + dz * dz <= 1;
}

/**
 * Computes a HairDeck `crop_box(head | hair, margin = 8%)` square-padded portrait framing box
 * around the head and upper hair region, gracefully falling back on narrow bounds.
 */
export function computePortraitCropBounds(
  bodyBounds: Bounds3,
  headFrame: HeadFrame,
  marginRatio = 0.08,
): Bounds3 {
  const W = headFrame.faceWidthW;
  const [sx, sy, sz] = headFrame.skullCenter;
  const [rx, ry, rz] = headFrame.skullRadii;
  const safeMargin = Number.isFinite(marginRatio) && marginRatio >= 0 ? marginRatio : 0.08;

  const headMinX = sx - Math.max(rx, 0.55 * W);
  const headMaxX = sx + Math.max(rx, 0.55 * W);
  const headMinY = Math.min(sy - ry, headFrame.faceCenter[1] - 0.547 * W);
  const headMaxY = Math.max(sy + ry, headFrame.faceTopO[1]);
  const headMinZ = sz - rz;
  const headMaxZ = Math.max(sz + rz, headFrame.faceCenter[2] + 0.12 * W);

  // Union skull with upper hair bounds without letting full skirts/legs pull down the crop.
  const hairMinYFloor = headMinY - 0.65 * W;
  const hairMaxYCap = headMaxY + 0.65 * W;
  const hairHalfXCap = 1.35 * W;

  const minX = Math.min(headMinX, Math.max(bodyBounds.minX, sx - hairHalfXCap));
  const maxX = Math.max(headMaxX, Math.min(bodyBounds.maxX, sx + hairHalfXCap));
  const minY = Math.min(headMinY, Math.max(bodyBounds.minY, hairMinYFloor));
  const maxY = Math.max(headMaxY, Math.min(bodyBounds.maxY, hairMaxYCap));
  const minZ = Math.min(headMinZ, Math.max(bodyBounds.minZ, sz - 1.15 * W));
  const maxZ = Math.max(headMaxZ, Math.min(bodyBounds.maxZ, sz + 1.15 * W));

  const rawWidth = Math.max(maxX - minX, 0.6 * W);
  const rawHeight = Math.max(maxY - minY, 0.6 * W);
  const padWidth = rawWidth * safeMargin;
  const padHeight = rawHeight * safeMargin;

  const halfSide = Math.max((rawWidth + padWidth * 2) * 0.5, (rawHeight + padHeight * 2) * 0.5);
  const midX = (minX + maxX) * 0.5;
  const midY = (minY + maxY) * 0.5;
  const zPad = Math.max(maxZ - minZ, 0.6 * W) * safeMargin;

  return {
    minX: midX - halfSide,
    maxX: midX + halfSide,
    minY: midY - halfSide,
    maxY: midY + halfSide,
    minZ: minZ - zPad,
    maxZ: maxZ + zPad,
    height: halfSide * 2,
  };
}
