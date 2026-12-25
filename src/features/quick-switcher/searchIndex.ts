export type QuickSwitcherKind = 'view' | 'settings' | 'game' | 'object' | 'collection' | 'action';

export interface QuickSwitcherItem {
  id: string;
  kind: QuickSwitcherKind;
  label: string;
  subtitle?: string;
  keywords?: string[];
  isSafe?: boolean;
  onSelect: () => void;
}

function fuzzyScore(needle: string, haystack: string): number {
  const n = needle.toLowerCase();
  const h = haystack.toLowerCase();
  if (!n) return 1;
  if (h === n) return 1000;
  if (h.startsWith(n)) return 800 - (h.length - n.length);
  const wordIdx = h.indexOf(` ${n}`);
  if (wordIdx >= 0) return 600 - wordIdx;
  const subIdx = h.indexOf(n);
  if (subIdx >= 0) return 400 - subIdx;

  let ni = 0;
  let streak = 0;
  let score = 0;
  for (let hi = 0; hi < h.length && ni < n.length; hi += 1) {
    if (h[hi] === n[ni]) {
      streak += 1;
      score += 10 + streak * 4;
      ni += 1;
    } else {
      streak = 0;
    }
  }
  return ni === n.length ? Math.min(350, score) : 0;
}

export function rankQuickSwitcherItems(
  items: readonly QuickSwitcherItem[],
  query: string,
  options: { safeModeActive?: boolean; limit?: number } = {},
): QuickSwitcherItem[] {
  const trimmed = query.trim();
  const safeMode = options.safeModeActive ?? false;
  const limit = options.limit ?? 80;

  const visible = safeMode ? items.filter((item) => item.isSafe !== false) : items;
  if (!trimmed) {
    return visible.slice(0, limit);
  }

  const scored: Array<{ item: QuickSwitcherItem; score: number }> = [];
  for (const item of visible) {
    let best = fuzzyScore(trimmed, item.label);
    if (item.subtitle) {
      best = Math.max(best, fuzzyScore(trimmed, item.subtitle) - 40);
    }
    if (item.keywords) {
      for (const kw of item.keywords) {
        best = Math.max(best, fuzzyScore(trimmed, kw) - 20);
      }
    }
    if (best > 0) {
      scored.push({ item, score: best });
    }
  }

  scored.sort((a, b) => b.score - a.score || a.item.label.localeCompare(b.item.label));
  return scored.slice(0, limit).map((entry) => entry.item);
}
