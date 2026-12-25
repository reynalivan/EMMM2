import { describe, expect, it } from 'vitest';
import { isEditableKeyboardTarget, isEditableTarget } from './isEditableTarget';

function el<K extends keyof HTMLElementTagNameMap>(tag: K, attrs: Record<string, string> = {}) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs)) node.setAttribute(key, value);
  document.body.appendChild(node);
  return node;
}

describe('editable target predicates', () => {
  it('treats text inputs, textareas and selects as editable for both', () => {
    for (const node of [el('input', { type: 'text' }), el('textarea'), el('select')]) {
      expect(isEditableTarget(node)).toBe(true);
      expect(isEditableKeyboardTarget(node)).toBe(true);
    }
  });

  it('only the broad predicate counts checkboxes and non-text inputs', () => {
    for (const type of ['checkbox', 'button', 'submit', 'reset']) {
      const node = el('input', { type });
      expect(isEditableTarget(node)).toBe(true);
      expect(isEditableKeyboardTarget(node)).toBe(false);
    }
  });

  it('handles contenteditable, including the empty attribute and false', () => {
    const empty = el('div', { contenteditable: '' });
    const off = el('div', { contenteditable: 'false' });
    expect(isEditableTarget(empty)).toBe(true);
    expect(isEditableKeyboardTarget(empty)).toBe(true);
    expect(isEditableTarget(off)).toBe(false);
    expect(isEditableKeyboardTarget(off)).toBe(false);
  });

  it('resolves SVG children and plain elements through their ancestors', () => {
    const host = el('div', { contenteditable: 'true' });
    const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    host.appendChild(svg);
    expect(isEditableTarget(svg)).toBe(true);
    expect(isEditableKeyboardTarget(svg)).toBe(true);
    expect(isEditableTarget(el('div'))).toBe(false);
    expect(isEditableTarget(null)).toBe(false);
    expect(isEditableKeyboardTarget(window)).toBe(false);
  });
});
