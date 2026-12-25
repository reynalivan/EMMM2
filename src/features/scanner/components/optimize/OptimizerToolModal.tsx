import type { ReactNode } from 'react';
import { AppModal } from '@/shared/ui/components/ui/AppModal';

interface OptimizerToolModalProps {
  open: boolean;
  title: string;
  description?: string;
  headerAction?: ReactNode;
  footer?: ReactNode;
  size?: 'default' | 'wide';
  onClose: () => void;
  children: ReactNode;
}

export function OptimizerToolModal({ size = 'default', ...rest }: OptimizerToolModalProps) {
  return (
    <AppModal
      {...rest}
      size={size === 'wide' ? 'wide' : 'md'}
      backdropClassName="bg-overlay-mask"
    />
  );
}
