import type { SkinTanUndertone } from '@/shared/api/tauri/bindings.gen';

export interface SkinTanSwatch {
  id: string;
  labelKey: string;
  pct: number;
}

export const SKIN_TAN_SWATCHES: SkinTanSwatch[] = [
  { id: 'porcelain', labelKey: 'tan_swatch_porcelain', pct: -60 },
  { id: 'orig', labelKey: 'tan_stage_original', pct: 0 },
  { id: 'golden', labelKey: 'tan_swatch_golden', pct: 25 },
  { id: 'caramel', labelKey: 'tan_swatch_caramel', pct: 45 },
  { id: 'bronze', labelKey: 'tan_stage_bronze', pct: 65 },
  { id: 'cocoa', labelKey: 'tan_swatch_cocoa', pct: 80 },
  { id: 'ebony', labelKey: 'tan_stage_ebony', pct: 100 },
];

function srgbToLinear(c: number): number {
  const s = c / 255;
  return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
}

function linearToSrgbU8(v: number): number {
  const c = Math.max(0, Math.min(1, v));
  const s = c <= 0.0031308 ? c * 12.92 : 1.055 * c ** (1 / 2.4) - 0.055;
  return Math.max(0, Math.min(255, Math.round(s * 255)));
}

function srgbToOklch(r: number, g: number, b: number): [number, number, number] {
  const lr = srgbToLinear(r);
  const lg = srgbToLinear(g);
  const lb = srgbToLinear(b);

  const l = Math.cbrt(0.4122214708 * lr + 0.5363325363 * lg + 0.0514459929 * lb);
  const m = Math.cbrt(0.2119034982 * lr + 0.6806995451 * lg + 0.1073969566 * lb);
  const s = Math.cbrt(0.0883024619 * lr + 0.2817188376 * lg + 0.6299787005 * lb);

  const okL = 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s;
  const okA = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
  const okB = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;

  return [okL, Math.hypot(okA, okB), Math.atan2(okB, okA)];
}

function oklchToLinearRgb(okL: number, c: number, h: number): [number, number, number] {
  const okA = c * Math.cos(h);
  const okB = c * Math.sin(h);

  const l_ = okL + 0.3963377774 * okA + 0.2158037573 * okB;
  const m_ = okL - 0.1055613458 * okA - 0.0638541728 * okB;
  const s_ = okL - 0.0894841775 * okA - 1.291485548 * okB;

  const l = l_ * l_ * l_;
  const m = m_ * m_ * m_;
  const s = s_ * s_ * s_;

  return [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ];
}

function inSrgbGamut(lr: number, lg: number, lb: number): boolean {
  return lr >= 0 && lr <= 1 && lg >= 0 && lg <= 1 && lb >= 0 && lb <= 1;
}

function oklchToSrgb(okL: number, c: number, h: number): string {
  let [lr, lg, lb] = oklchToLinearRgb(okL, c, h);
  if (!inSrgbGamut(lr, lg, lb) && c > 0.001) {
    let lo = 0;
    let hi = c;
    for (let i = 0; i < 6; i += 1) {
      const mid = (lo + hi) * 0.5;
      const [tr, tg, tb] = oklchToLinearRgb(okL, mid, h);
      if (inSrgbGamut(tr, tg, tb)) {
        lo = mid;
        lr = tr;
        lg = tg;
        lb = tb;
      } else {
        hi = mid;
      }
    }
    if (!inSrgbGamut(lr, lg, lb)) {
      [lr, lg, lb] = oklchToLinearRgb(okL, lo, h);
    }
  }
  return `rgb(${linearToSrgbU8(lr)},${linearToSrgbU8(lg)},${linearToSrgbU8(lb)})`;
}

/**
 * Mirrors Rust `transform_diffuse_tan_with_ref` so the 2D preview sphere and swatch dots
 * match actual exported DDS colors across all tan percentages and undertones.
 */
export function tanPreviewRgb(
  baseRgb: [number, number, number],
  tonePct: number,
  undertone: SkinTanUndertone,
): string {
  if (tonePct === 0) {
    return `rgb(${baseRgb[0]},${baseRgb[1]},${baseRgb[2]})`;
  }
  const [l, c, h] = srgbToOklch(baseRgb[0], baseRgb[1], baseRgb[2]);

  if (tonePct < 0) {
    // Porcelain / Skin Brightening preview matching Rust `apply_skin_brighten_and_contour`.
    const bEff = Math.min(100, Math.abs(tonePct)) / 100;
    const targetHue = undertone === 'cool' ? 0.56 : undertone === 'neutral' ? 0.72 : 0.84;
    const lNew = Math.max(0, Math.min(0.96, l + (0.955 - l) * (0.58 * bEff)));
    const cNew = Math.max(0, Math.min(0.17, c * (1 - 0.34 * bEff)));
    let dh = targetHue - h;
    while (dh > Math.PI) dh -= Math.PI * 2;
    while (dh < -Math.PI) dh += Math.PI * 2;
    return oklchToSrgb(lNew, cNew, h + dh * (0.28 * bEff));
  }

  const eff = Math.min(100, tonePct) / 100;
  const [targetHue, peakC, ebonyC] =
    undertone === 'cool'
      ? [0.6, 0.056, 0.04]
      : undertone === 'neutral'
        ? [0.74, 0.058, 0.042]
        : [0.68, 0.072, 0.052];

  const lNorm = Math.max(0, Math.min(1, l));
  const lEbony = 0.17 + 0.26 * lNorm ** 1.3;
  const lNew = Math.max(0.18, Math.min(1, lNorm + (lEbony - lNorm) * eff ** 0.88));

  const bell = Math.sin(Math.PI * eff);
  const lChromaGuard = Math.max(0.55, Math.min(1.15, lNew / 0.42));
  const melaninC = (ebonyC * eff ** 0.75 + (peakC - ebonyC * 0.7) * bell * 0.65) * lChromaGuard;
  const cNew = Math.max(0, Math.min(0.17, Math.max(c * (1 - 0.15 * eff), melaninC)));

  let dh = targetHue - h;
  while (dh > Math.PI) dh -= Math.PI * 2;
  while (dh < -Math.PI) dh += Math.PI * 2;
  const hNew = h + dh * (0.85 * eff);

  return oklchToSrgb(lNew, cNew, hNew);
}

export function buildOklchSphereGradient(tanPct: number, undertone: SkinTanUndertone): string {
  const hi = tanPreviewRgb([249, 228, 215], tanPct, undertone);
  const mid = tanPreviewRgb([228, 186, 162], tanPct, undertone);
  const rim = tanPreviewRgb([162, 114, 96], tanPct, undertone);
  return `radial-gradient(circle at 36% 32%, ${hi} 0%, ${mid} 52%, ${rim} 100%)`;
}
