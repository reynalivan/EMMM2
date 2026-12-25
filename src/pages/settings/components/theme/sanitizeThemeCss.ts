const UNSAFE_CSS_VALUE_RE = /url\s*\(|expression\s*\(|@import|;|[{}]|\/\*|\*\/|\\/i;

/**
 * Strips potentially dangerous CSS tokens from imported custom theme values.
 * Blocks `url()`, `@import`, `expression()`, block delimiters, comments, and escapes.
 */
export function sanitizeThemeCssValue(value: string | undefined): string | null {
  if (!value) return null;
  const trimmed = value.trim();
  if (!trimmed || UNSAFE_CSS_VALUE_RE.test(trimmed)) return null;
  return trimmed;
}
