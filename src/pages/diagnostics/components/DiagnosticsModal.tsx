import type { ReactNode } from 'react';
import { AppModal } from '@/shared/ui/components/ui/AppModal';

interface DiagnosticsModalProps {
  open: boolean;
  title: string;
  description?: string;
  headerAction?: ReactNode;
  footer?: ReactNode;
  size?: 'default' | 'wide';
  bodyClassName?: string;
  onClose: () => void;
  children: ReactNode;
}

export function DiagnosticsModal(props: DiagnosticsModalProps) {
  return (
    <AppModal
      {...props}
      footerClassName="flex flex-wrap items-center justify-between gap-2 border-t border-base-content/10 bg-base-200/35 px-4 py-3 pb-[max(0.75rem,env(safe-area-inset-bottom))] sm:px-5"
    />
  );
}
