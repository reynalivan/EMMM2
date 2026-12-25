import { useSyncExternalStore } from 'react';
import { useReducedMotion } from 'motion/react';
import {
  getReduceMotionOverride,
  subscribeReduceMotionOverride,
} from '@/shared/lib/displayComfort';

/**
 * A wrapper hook around Motion's useReducedMotion combined with EMMM's
 * Display Comfort reduce-motion override.
 * Returns true if the user has requested to minimize non-essential motion.
 */
export function usePrefersReducedMotion() {
  const prefersReducedMotion = useReducedMotion() ?? false;
  const overrideReducedMotion = useSyncExternalStore(
    subscribeReduceMotionOverride,
    getReduceMotionOverride,
    () => false,
  );
  return prefersReducedMotion || overrideReducedMotion;
}
