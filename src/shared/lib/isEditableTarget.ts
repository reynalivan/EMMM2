const NON_TEXT_INPUT_TYPES = new Set(['checkbox', 'button', 'submit', 'reset']);

/**
 * True when the target is any form control (including checkboxes and buttons-as-inputs) or a
 * contenteditable region. Use it to keep global shortcuts away from every focused control.
 */
export function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false;
  if (target.closest('input, textarea, select')) return true;
  return isInsideContentEditable(target);
}

/**
 * True only when the user can type text into the target: text-like inputs, textareas, selects
 * and contenteditable regions. Checkboxes, buttons and other non-text inputs do not count, so
 * shortcuts keep working while they are focused.
 */
export function isEditableKeyboardTarget(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false;
  const control = target.closest('input, textarea, select');
  if (control instanceof HTMLInputElement) return !NON_TEXT_INPUT_TYPES.has(control.type);
  if (control) return true;
  return isInsideContentEditable(target);
}

function isInsideContentEditable(target: Element): boolean {
  if (target instanceof HTMLElement && target.isContentEditable) return true;
  const editable = target.closest('[contenteditable]');
  return editable !== null && editable.getAttribute('contenteditable') !== 'false';
}
