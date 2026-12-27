import { describe, expect, it } from 'vitest';
import {
  buildDefaultToggleVars,
  computeHiddenDrawIdsByCondition,
  evaluateDrawCondition,
  resolveActiveDrawsWithFallback,
} from './conditionEval';

describe('evaluateDrawCondition', () => {
  it('evaluates equality, inequality, conjunction, disjunction, and negation', () => {
    const vars = { $coat: 1, $hat: 0, $shoes: 2 };

    expect(evaluateDrawCondition('$coat == 1', vars)).toBe(true);
    expect(evaluateDrawCondition('$coat == 0', vars)).toBe(false);
    expect(evaluateDrawCondition('$hat != 1', vars)).toBe(true);
    expect(evaluateDrawCondition('$coat == 1 && $shoes == 2', vars)).toBe(true);
    expect(evaluateDrawCondition('$coat == 1 && $hat == 1', vars)).toBe(false);
    expect(evaluateDrawCondition('$hat == 1 || $shoes == 2', vars)).toBe(true);
    expect(evaluateDrawCondition('!$hat && ($coat == 1 || $shoes == 0)', vars)).toBe(true);
    expect(evaluateDrawCondition('!($coat == 1)', vars)).toBe(false);
  });

  it('evaluates numeric comparison operators (<, >, <=, >=) for multi-state toggle mods', () => {
    const vars = { $bodysuitbottom: 1, $pregnancy: 0, $tattoo: 2 };
    expect(evaluateDrawCondition('$bodysuitbottom > 0 && $bodysuitbottom < 3', vars)).toBe(true);
    expect(evaluateDrawCondition('$bodysuitbottom >= 1 && $bodysuitbottom <= 1', vars)).toBe(true);
    expect(evaluateDrawCondition('$pregnancy > 0', vars)).toBe(false);
    expect(evaluateDrawCondition('$tattoo >= 2 && $tattoo < 2', vars)).toBe(false);
  });

  it('defaults missing variables to 0 and fails open for empty or unsupported syntax', () => {
    expect(evaluateDrawCondition('$unknown == 0', {})).toBe(true);
    expect(evaluateDrawCondition('$unknown == 1', {})).toBe(false);
    expect(evaluateDrawCondition(null, {})).toBe(true);
    expect(evaluateDrawCondition('', {})).toBe(true);
    expect(evaluateDrawCondition('custom_macro(1, 2)', {})).toBe(true);
  });

  it('derives default toggle values and computes hidden draw IDs from mesh conditions', () => {
    const vars = buildDefaultToggleVars([
      { var_name: '$hair', default_value: 1 },
      { var_name: '$cloak', default_value: 0 },
    ]);
    expect(vars).toEqual({ $hair: 1, $cloak: 0 });

    const hidden = computeHiddenDrawIdsByCondition(
      [
        { id: 'base', condition: null },
        { id: 'hair-short', condition: '$hair == 0' },
        { id: 'hair-long', condition: '$hair == 1' },
      ],
      vars,
    );
    expect(Array.from(hidden)).toEqual(['hair-short']);
  });

  it('activates the first populated swap variant when default toggle yields only baseasset face draws', () => {
    const draws = [
      { id: 'merged.ini::Body::0', condition: '!($swapvar == 0) && $swapvar == 1' },
      {
        id: 'merged.ini::Body::1',
        condition: '!($swapvar == 0) && !($swapvar == 1) && $swapvar == 2',
      },
      { id: 'baseasset-txt-Bronya-heada', condition: null },
      { id: 'baseasset-txt-Bronya-headb', condition: null },
    ];
    const toggles = [{ var_name: '$swapvar', values: [0, 1, 2], default_value: 0 }];

    const auto = resolveActiveDrawsWithFallback(draws, toggles);
    expect(auto.effectiveVars.$swapvar).toBe(1);
    expect(auto.resolvedToggles[0]!.default_value).toBe(1);
    expect(auto.activeDraws.map((d) => d.id)).toEqual([
      'merged.ini::Body::0',
      'baseasset-txt-Bronya-heada',
      'baseasset-txt-Bronya-headb',
    ]);

    // Explicit user selection of 0 is respected without overriding.
    const explicit = resolveActiveDrawsWithFallback(draws, toggles, { $swapvar: 0 });
    expect(explicit.activeDraws.map((d) => d.id)).toEqual([
      'baseasset-txt-Bronya-heada',
      'baseasset-txt-Bronya-headb',
    ]);
  });
});
