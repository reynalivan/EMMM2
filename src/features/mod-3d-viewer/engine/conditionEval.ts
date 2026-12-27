export type ConditionVarMap = Readonly<Record<string, number>>;

type Token =
  | { kind: 'var'; name: string }
  | { kind: 'num'; value: number }
  | { kind: 'op'; value: '&&' | '||' | '==' | '!=' | '<=' | '>=' | '<' | '>' | '!' | '(' | ')' };

function tokenize(expr: string): Token[] | null {
  const tokens: Token[] = [];
  let i = 0;
  while (i < expr.length) {
    const ch = expr[i];
    if (/\s/.test(ch)) {
      i += 1;
      continue;
    }
    if (ch === '(' || ch === ')') {
      tokens.push({ kind: 'op', value: ch });
      i += 1;
      continue;
    }
    const two = expr.slice(i, i + 2);
    if (
      two === '&&' ||
      two === '||' ||
      two === '==' ||
      two === '!=' ||
      two === '<=' ||
      two === '>='
    ) {
      tokens.push({ kind: 'op', value: two });
      i += 2;
      continue;
    }
    if (ch === '!' || ch === '<' || ch === '>') {
      tokens.push({ kind: 'op', value: ch });
      i += 1;
      continue;
    }
    if (ch === '$') {
      const rest = expr.slice(i + 1);
      const match = /^[A-Za-z0-9_.:\\-]+/.exec(rest);
      if (!match) {
        return null;
      }
      tokens.push({ kind: 'var', name: `$${match[0].toLowerCase()}` });
      i += 1 + match[0].length;
      continue;
    }
    const numMatch = /^-?\d+(?:\.\d+)?/.exec(expr.slice(i));
    if (numMatch) {
      tokens.push({ kind: 'num', value: Number(numMatch[0]) });
      i += numMatch[0].length;
      continue;
    }
    // Unsupported operator or identifier: fail open so complex shader draws remain visible.
    return null;
  }
  return tokens;
}

class ConditionParser {
  private pos = 0;
  constructor(
    private readonly tokens: Token[],
    private readonly vars: ConditionVarMap,
  ) {}

  parse(): boolean {
    const value = this.parseOr();
    return this.pos === this.tokens.length ? value : true;
  }

  private peek(): Token | undefined {
    return this.tokens[this.pos];
  }

  private peekOp(expected: Extract<Token, { kind: 'op' }>['value']): boolean {
    const tok = this.peek();
    return tok?.kind === 'op' && tok.value === expected;
  }

  private parseOr(): boolean {
    let left = this.parseAnd();
    while (this.peekOp('||')) {
      this.pos += 1;
      const right = this.parseAnd();
      left = left || right;
    }
    return left;
  }

  private parseAnd(): boolean {
    let left = this.parseUnary();
    while (this.peekOp('&&')) {
      this.pos += 1;
      const right = this.parseUnary();
      left = left && right;
    }
    return left;
  }

  private parseUnary(): boolean {
    if (this.peekOp('!')) {
      this.pos += 1;
      return !this.parseUnary();
    }
    return this.parseComparison();
  }

  private parseComparison(): boolean {
    const leftVal = this.parseAtom();
    const next = this.peek();
    if (
      next?.kind === 'op' &&
      (next.value === '==' ||
        next.value === '!=' ||
        next.value === '<' ||
        next.value === '>' ||
        next.value === '<=' ||
        next.value === '>=')
    ) {
      this.pos += 1;
      const rightVal = this.parseAtom();
      if (leftVal === null || rightVal === null) {
        return true;
      }
      switch (next.value) {
        case '==':
          return Math.abs(leftVal - rightVal) < 1e-6;
        case '!=':
          return Math.abs(leftVal - rightVal) >= 1e-6;
        case '<':
          return leftVal < rightVal - 1e-6;
        case '>':
          return leftVal > rightVal + 1e-6;
        case '<=':
          return leftVal <= rightVal + 1e-6;
        case '>=':
          return leftVal >= rightVal - 1e-6;
      }
    }
    if (leftVal === null) {
      return true;
    }
    return Math.abs(leftVal) >= 1e-6;
  }

  private parseAtom(): number | null {
    const tok = this.peek();
    if (!tok) {
      return null;
    }
    if (tok.kind === 'op' && tok.value === '(') {
      this.pos += 1;
      const inner = this.parseOr();
      if (this.peekOp(')')) {
        this.pos += 1;
      }
      return inner ? 1 : 0;
    }
    if (tok.kind === 'var') {
      this.pos += 1;
      if (Object.prototype.hasOwnProperty.call(this.vars, tok.name)) {
        return this.vars[tok.name]!;
      }
      // Support namespaced 3DMigoto variables like `$\kelin\master\swapvar` matching `$swapvar`.
      if (tok.name.includes('\\')) {
        const tail = tok.name.split('\\').pop();
        if (tail) {
          const shortKey = `$${tail}`;
          if (Object.prototype.hasOwnProperty.call(this.vars, shortKey)) {
            return this.vars[shortKey]!;
          }
        }
      }
      return 0;
    }
    if (tok.kind === 'num') {
      this.pos += 1;
      return tok.value;
    }
    return null;
  }
}

/**
 * Evaluates a normalized 3DMigoto `if`/`elif` boolean condition against active `$var` values.
 * Unconditional (`null`/empty) or unparseable expressions default to `true` so base meshes remain visible.
 */
export function evaluateDrawCondition(
  condition: string | null | undefined,
  vars: Readonly<Record<string, number>>,
): boolean {
  const trimmed = condition?.trim();
  if (!trimmed) {
    return true;
  }
  const normalizedVars: Record<string, number> = {};
  for (const [k, v] of Object.entries(vars)) {
    const key = k.startsWith('$') ? k.toLowerCase() : `$${k.toLowerCase()}`;
    normalizedVars[key] = v;
  }
  const tokens = tokenize(trimmed);
  if (!tokens || tokens.length === 0) {
    return true;
  }
  try {
    return new ConditionParser(tokens, normalizedVars).parse();
  } catch {
    return true;
  }
}

export function buildDefaultToggleVars(
  toggles?: ReadonlyArray<{ var_name: string; default_value: number }>,
): Record<string, number> {
  const vars: Record<string, number> = {};
  if (!toggles) return vars;
  for (const toggle of toggles) {
    vars[toggle.var_name] = toggle.default_value;
  }
  return vars;
}

export function computeHiddenDrawIdsByCondition(
  meshes: ReadonlyArray<{ id?: string; condition?: string | null }>,
  vars: Readonly<Record<string, number>>,
): Set<string> {
  const hidden = new Set<string>();
  meshes.forEach((mesh, index) => {
    if (!evaluateDrawCondition(mesh.condition, vars)) {
      hidden.add(mesh.id ?? `draw-${index}`);
    }
  });
  return hidden;
}

export interface ToggleDescriptorLike {
  var_name: string;
  values: number[];
  default_value: number;
}

/**
 * Selects active draws for the current toggle state, keeping base-asset face draws
 * independent from mod body draws. When no explicit user toggle map is provided and the
 * default toggle values activate zero mod draws (e.g. `$swapvar == 0` = vanilla/empty on
 * multi-swap mods like Bronya), automatically falls back to the first variant value that
 * activates at least one mod draw and updates the returned toggle defaults to stay in sync.
 */
export function resolveActiveDrawsWithFallback<
  TDraw extends { id: string; condition?: string | null },
  TToggle extends ToggleDescriptorLike,
>(
  draws: readonly TDraw[],
  toggles: readonly TToggle[] | undefined,
  explicitVars?: Readonly<Record<string, number>>,
): {
  activeDraws: TDraw[];
  effectiveVars: Record<string, number>;
  resolvedToggles: TToggle[];
} {
  const safeToggles = toggles ?? [];
  const baseVars: Record<string, number> = explicitVars
    ? { ...explicitVars }
    : buildDefaultToggleVars(safeToggles);
  const resolvedToggles = safeToggles.map((t) => ({ ...t }));

  const isBaseAsset = (draw: TDraw): boolean => draw.id.startsWith('baseasset-');
  const modDraws = draws.filter((d) => !isBaseAsset(d));
  let activeModCount = modDraws.filter((d) => evaluateDrawCondition(d.condition, baseVars)).length;

  let forcedModCondition: string | null = null;
  if (!explicitVars && modDraws.length > 0 && activeModCount === 0) {
    outer: for (let i = 0; i < resolvedToggles.length; i += 1) {
      const toggle = resolvedToggles[i]!;
      for (const candidateVal of toggle.values) {
        if (Math.abs(candidateVal - toggle.default_value) < 1e-6) continue;
        const nextVars = { ...baseVars, [toggle.var_name]: candidateVal };
        const count = modDraws.filter((d) => evaluateDrawCondition(d.condition, nextVars)).length;
        if (count > 0) {
          baseVars[toggle.var_name] = candidateVal;
          toggle.default_value = candidateVal;
          activeModCount = count;
          break outer;
        }
      }
    }
    if (activeModCount === 0) {
      forcedModCondition = modDraws.find((d) => Boolean(d.condition))?.condition ?? null;
    }
  }

  const activeDraws = draws.filter((d) => {
    if (isBaseAsset(d)) {
      return evaluateDrawCondition(d.condition, baseVars);
    }
    if (forcedModCondition !== null) {
      return !d.condition || d.condition === forcedModCondition;
    }
    return evaluateDrawCondition(d.condition, baseVars);
  });

  return { activeDraws, effectiveVars: baseVars, resolvedToggles };
}
