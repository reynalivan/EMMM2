import { useRef, type ReactNode } from 'react';
import { useDialogSync } from '@/shared/lib/hooks/useDialogSync';

export function ImportResultDialog({
  children,
  onClose,
}: {
  children: ReactNode;
  onClose: () => void;
}) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  useDialogSync(dialogRef, true);
  return (
    <dialog
      ref={dialogRef}
      className="modal"
      aria-labelledby="import-result-title"
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
    >
      {children}
    </dialog>
  );
}
