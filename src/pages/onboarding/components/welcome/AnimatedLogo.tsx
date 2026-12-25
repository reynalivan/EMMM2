import { useEffect, useState } from 'react';
import { usePrefersReducedMotion } from '../../../../shared/lib/hooks/usePrefersReducedMotion';

export default function AnimatedLogo() {
  const prefersReduced = usePrefersReducedMotion();
  const [toggled, setToggled] = useState(false);

  useEffect(() => {
    if (prefersReduced) return;
    const enterTimer = window.setTimeout(() => setToggled(true), 380);
    const resetTimer = window.setTimeout(() => setToggled(false), 1220);
    return () => {
      window.clearTimeout(enterTimer);
      window.clearTimeout(resetTimer);
    };
  }, [prefersReduced]);

  return (
    <span
      onClick={() => {
        if (!prefersReduced) setToggled((prev) => !prev);
      }}
      onMouseEnter={() => {
        if (!prefersReduced) setToggled(true);
      }}
      onMouseLeave={() => {
        if (!prefersReduced) setToggled(false);
      }}
      className="flex h-full w-full cursor-pointer items-center justify-center rounded-2xl bg-gradient-to-br from-primary/85 to-primary p-2 text-primary-content shadow-md shadow-primary/20 transition-transform duration-300 ease-out hover:scale-105 active:scale-95 motion-reduce:transition-none"
    >
      <svg
        data-testid="logo"
        viewBox="0 0 450 450"
        fill="none"
        xmlns="http://www.w3.org/2000/svg"
        className="h-full w-full"
        aria-hidden="true"
      >
        <path
          d="M302.783 63.75H136.5C98.1162 63.75 67 94.8662 67 133.25C67 171.634 98.1162 202.75 136.5 202.75H189.996C208.55 202.75 226.428 195.779 240.086 183.22L370 63.75V171.5"
          stroke="currentColor"
          strokeWidth="34"
          strokeMiterlimit="16"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
        <path
          d="M299 247H136.5C98.1162 247 67 278.116 67 316.5C67 354.884 98.1162 386 136.5 386H296C336.869 386 370 352.869 370 312V304"
          stroke="currentColor"
          strokeWidth="34"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
        <circle
          cx="136.5"
          cy="132.5"
          r="40.5"
          fill="currentColor"
          style={{
            transform: toggled ? 'translateX(76px)' : 'translateX(0px)',
            transition: prefersReduced
              ? 'none'
              : 'transform 560ms cubic-bezier(0.34, 1.56, 0.64, 1)',
          }}
        />
        <circle
          cx="300.5"
          cy="316.5"
          r="40.5"
          fill="currentColor"
          style={{
            transform: toggled ? 'translateX(-76px)' : 'translateX(0px)',
            transition: prefersReduced
              ? 'none'
              : 'transform 560ms cubic-bezier(0.34, 1.56, 0.64, 1)',
          }}
        />
      </svg>
    </span>
  );
}
