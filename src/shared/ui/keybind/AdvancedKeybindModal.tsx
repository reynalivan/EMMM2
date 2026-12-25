import { useDialogSync } from '../../lib/hooks/useDialogSync';
import React, { useState, useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { Keyboard, Check, RotateCcw, X } from 'lucide-react';
import { mapBrowserKeyTo3DMigoto, mapBrowserMouseButtonTo3DMigoto } from './keyMapper';
import { formatKeyTokenLabel } from '../../lib/keybindLabels';
import { formatKeybindValue, parseKeybindValue } from './keybindValue';
import { validateKeyBinding } from './keybindingValidator';

export interface AdvancedKeybindModalProps {
  isOpen: boolean;
  onClose: () => void;
  onApply: (formattedKey: string) => void;
  initialValue?: string;
  objectName?: string;
  folderName?: string;
}

export const AdvancedKeybindModal: React.FC<AdvancedKeybindModalProps> = ({
  isOpen,
  onClose,
  onApply,
  initialValue = '',
  objectName,
  folderName,
}) => {
  const { t } = useTranslation(['preview', 'common']);
  const [isListening, setIsListening] = useState(true);

  const initial = parseKeybindValue(initialValue);
  const [ctrlKey, setCtrlKey] = useState(initial.ctrlKey);
  const [altKey, setAltKey] = useState(initial.altKey);
  const [shiftKey, setShiftKey] = useState(initial.shiftKey);

  const [noCtrl, setNoCtrl] = useState(initial.noCtrl);
  const [noAlt, setNoAlt] = useState(initial.noAlt);
  const [noShift, setNoShift] = useState(initial.noShift);

  const [mainKey, setMainKey] = useState<string | null>(initial.mainKey);

  const dialogRef = useRef<HTMLDialogElement>(null);
  const overlayRef = useRef<HTMLDivElement>(null);

  // Handle modal open/close
  useDialogSync(dialogRef, isOpen);

  useEffect(() => {
    if (!isOpen) return;
    const next = parseKeybindValue(initialValue);
    setCtrlKey(next.ctrlKey);
    setAltKey(next.altKey);
    setShiftKey(next.shiftKey);
    setNoCtrl(next.noCtrl);
    setNoAlt(next.noAlt);
    setNoShift(next.noShift);
    setMainKey(next.mainKey);
    setIsListening(true);
  }, [initialValue, isOpen]);

  // Focus the overlay when listening
  useEffect(() => {
    if (isListening && overlayRef.current && isOpen) {
      overlayRef.current.focus();
    }
  }, [isListening, isOpen]);

  const handleKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (!isListening) return;

    e.preventDefault();
    e.stopPropagation();

    const mapped = mapBrowserKeyTo3DMigoto(e);

    setCtrlKey(e.ctrlKey);
    setAltKey(e.altKey);
    setShiftKey(e.shiftKey);

    // Default to strict modifiers if the actual modifier wasn't pressed
    setNoCtrl(!e.ctrlKey);
    setNoAlt(!e.altKey);
    setNoShift(!e.shiftKey);

    if (mapped) {
      setMainKey(mapped);
      setIsListening(false); // Stop listening once a full key combo is pressed
    } else {
      setMainKey(null); // Just modifiers so far
    }
  };

  const handleMouseDown = (e: React.MouseEvent<HTMLDivElement>) => {
    if (!isListening) return;
    const mapped = mapBrowserMouseButtonTo3DMigoto(e.button);
    if (!mapped) return;

    e.preventDefault();
    e.stopPropagation();

    setCtrlKey(e.ctrlKey);
    setAltKey(e.altKey);
    setShiftKey(e.shiftKey);
    setNoCtrl(!e.ctrlKey);
    setNoAlt(!e.altKey);
    setNoShift(!e.shiftKey);
    setMainKey(mapped);
    setIsListening(false);
  };

  const handleCancel = () => {
    onClose();
  };

  const formattedValue = mainKey
    ? formatKeybindValue({ ctrlKey, altKey, shiftKey, noCtrl, noAlt, noShift }, mainKey)
    : null;
  const validationError = formattedValue ? validateKeyBinding(formattedValue) : null;

  const handleApply = () => {
    if (!formattedValue || validationError) {
      if (!formattedValue) {
        onClose();
      }
      return;
    }

    onApply(formattedValue);
    onClose();
  };

  // Prevent closing when clicking inside the modal box
  const handleDialogClick = (e: React.MouseEvent) => {
    if (e.target === dialogRef.current) {
      onClose();
    }
  };

  if (!isOpen) return null;

  return (
    <dialog
      ref={dialogRef}
      className="modal bg-overlay-mask"
      onClick={handleDialogClick}
      onClose={onClose}
    >
      <div className="modal-box flex max-h-[calc(100dvh-1.5rem)] w-[calc(100%-1.5rem)] max-w-md flex-col overflow-hidden border border-base-content/10 bg-base-100 p-0 shadow-none">
        <div className="flex shrink-0 flex-col gap-2 border-b border-base-content/10 px-4 pb-3 pt-5">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2">
              <Keyboard className="text-base-content/65" size={18} />
              <h3 className="text-base font-medium">{t('preview:ini_editor.advanced_capture')}</h3>
            </div>
            <button className="btn btn-sm btn-circle btn-ghost" onClick={handleCancel}>
              <X size={16} />
            </button>
          </div>
          {(objectName || folderName) && (
            <div className="flex min-w-0 flex-col items-start gap-1 text-sm">
              {objectName && (
                <span className="truncate font-medium text-base-content/75" title={objectName}>
                  {objectName}
                </span>
              )}
              {folderName && (
                <span className="max-w-full truncate rounded border border-base-content/10 bg-base-100 px-2 py-0.5 font-mono text-xs text-base-content/70">
                  {folderName}
                </span>
              )}
            </div>
          )}
        </div>

        <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto p-4">
          <div className="flex min-w-0 items-center gap-2 text-xs">
            <span className="shrink-0 text-base-content/55">
              {t('preview:ini_editor.original_key')}
            </span>
            {initialValue ? (
              <span className="inline-flex min-w-0 items-center gap-1.5">
                <kbd className="kbd kbd-xs max-w-full truncate font-mono text-base-content/80">
                  {initialValue}
                </kbd>
                {formatKeyTokenLabel(initialValue) !== initialValue && (
                  <span className="text-base-content/60">
                    ({formatKeyTokenLabel(initialValue)})
                  </span>
                )}
              </span>
            ) : (
              <span className="text-base-content/45">{t('common:status.not_set')}</span>
            )}
          </div>

          {/* Capture Area */}
          <div
            ref={overlayRef}
            tabIndex={0}
            onKeyDown={handleKeyDown}
            onMouseDown={handleMouseDown}
            onContextMenu={(e) => {
              if (isListening) e.preventDefault();
            }}
            onClick={() => {
              if (isListening) overlayRef.current?.focus();
            }}
            className={`
              relative flex h-28 w-full items-center justify-center rounded-md outline-none
              border transition-colors duration-200 motion-reduce:transition-none
              ${
                isListening
                  ? 'cursor-pointer border-primary/70 bg-base-200/50'
                  : mainKey
                    ? 'border-success/50 bg-success/10'
                    : 'border-base-content/20 bg-base-100/50'
              }
            `}
          >
            {isListening ? (
              <div className="flex flex-col items-center gap-2 text-base-content/75">
                <Keyboard size={22} />
                <span className="text-sm font-medium">
                  {t('preview:ini_editor.press_key_combo')}
                </span>
              </div>
            ) : mainKey ? (
              <div className="flex w-full items-center justify-between gap-3 px-4">
                <div className="flex min-w-0 flex-wrap items-center justify-center gap-2 font-mono text-base font-medium">
                  {ctrlKey && (
                    <kbd className="kbd border-base-content/15 text-base-content/75">
                      {t('preview:ini_editor.modifier_ctrl')}
                    </kbd>
                  )}
                  {altKey && (
                    <kbd className="kbd border-base-content/15 text-base-content/75">
                      {t('preview:ini_editor.modifier_alt')}
                    </kbd>
                  )}
                  {shiftKey && (
                    <kbd className="kbd border-base-content/15 text-base-content/75">
                      {t('preview:ini_editor.modifier_shift')}
                    </kbd>
                  )}
                  <kbd className="kbd kbd-lg border-base-content/20 bg-base-200 text-base-content shadow-none">
                    {formatKeyTokenLabel(mainKey)}
                  </kbd>
                  {formatKeyTokenLabel(mainKey) !== mainKey && (
                    <span className="font-mono text-xs text-base-content/60">({mainKey})</span>
                  )}
                </div>
                <span className="sr-only" role="status">
                  {t('preview:ini_editor.key_captured')}
                </span>
                <div className="flex shrink-0 items-center gap-1.5">
                  <Check
                    size={22}
                    aria-hidden="true"
                    className="animate-in zoom-in-95 fade-in duration-200 text-success motion-reduce:animate-none"
                  />
                  <button
                    type="button"
                    className="btn btn-ghost btn-sm btn-square text-base-content/65 hover:text-base-content"
                    onClick={(event) => {
                      event.stopPropagation();
                      setIsListening(true);
                    }}
                    aria-label={t('preview:ini_editor.recapture_key')}
                    title={t('preview:ini_editor.recapture_key')}
                  >
                    <RotateCcw size={16} aria-hidden="true" />
                  </button>
                </div>
              </div>
            ) : (
              <div className="flex items-center gap-2 text-base-content/70">
                <Keyboard size={18} />
                <span className="text-sm font-medium">
                  {t('preview:ini_editor.press_key_combo')}
                </span>
              </div>
            )}
          </div>

          {validationError && (
            <p className="text-xs text-error" role="alert">
              {validationError}
            </p>
          )}

          {/* Modifier Toggles */}
          <div className="border-t border-base-content/10 pt-3">
            <div className="mb-1 text-sm font-medium text-base-content/80">
              {t('preview:ini_editor.strict_modifiers')}
            </div>

            <p className="mb-2 text-xs leading-relaxed text-base-content/55">
              {t('preview:ini_editor.strict_modifiers_hint')}
            </p>

            <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
              <label
                className={`flex items-center gap-2 cursor-pointer transition-opacity ${shiftKey ? 'pointer-events-none opacity-40 grayscale' : 'hover:opacity-80'}`}
                title={shiftKey ? t('preview:ini_editor.shift_restriction_disabled') : ''}
              >
                <input
                  type="checkbox"
                  className="checkbox checkbox-xs checkbox-primary"
                  checked={noShift && !shiftKey}
                  onChange={(e) => setNoShift(e.target.checked)}
                  disabled={shiftKey}
                />
                <span className="text-xs font-medium">{t('preview:ini_editor.no_shift')}</span>
              </label>

              <label
                className={`flex items-center gap-2 cursor-pointer transition-opacity ${ctrlKey ? 'pointer-events-none opacity-40 grayscale' : 'hover:opacity-80'}`}
                title={ctrlKey ? t('preview:ini_editor.ctrl_restriction_disabled') : ''}
              >
                <input
                  type="checkbox"
                  className="checkbox checkbox-xs checkbox-primary"
                  checked={noCtrl && !ctrlKey}
                  onChange={(e) => setNoCtrl(e.target.checked)}
                  disabled={ctrlKey}
                />
                <span className="text-xs font-medium">{t('preview:ini_editor.no_ctrl')}</span>
              </label>

              <label
                className={`flex items-center gap-2 cursor-pointer transition-opacity ${altKey ? 'pointer-events-none opacity-40 grayscale' : 'hover:opacity-80'}`}
                title={altKey ? t('preview:ini_editor.alt_restriction_disabled') : ''}
              >
                <input
                  type="checkbox"
                  className="checkbox checkbox-xs checkbox-primary"
                  checked={noAlt && !altKey}
                  onChange={(e) => setNoAlt(e.target.checked)}
                  disabled={altKey}
                />
                <span className="text-xs font-medium">{t('preview:ini_editor.no_alt')}</span>
              </label>
            </div>
          </div>
        </div>

        <div className="flex shrink-0 items-center justify-end gap-2 border-t border-base-content/10 px-4 py-3">
          <button className="btn btn-ghost btn-sm" onClick={handleCancel}>
            {t('common:actions.cancel')}
          </button>
          <button
            className="btn btn-primary btn-sm min-w-25"
            onClick={handleApply}
            disabled={!mainKey || Boolean(validationError)}
          >
            <Check size={16} />
            {t('common:actions.apply')}
          </button>
        </div>
      </div>
    </dialog>
  );
};
