import { cn } from '@/shared/lib/utils';
import {
  resolveInputGlyph,
  splitInputChord,
  type InputGlyphStyle,
} from '@/shared/lib/inputGlyphMap';

interface InputGlyphProps {
  chord: string;
  style?: InputGlyphStyle;
  className?: string;
}

export function InputGlyph({ chord, style = 'xbox', className }: InputGlyphProps) {
  const parts = splitInputChord(chord);
  if (parts.length === 0) return null;

  return (
    <span
      className={cn('inline-flex items-center gap-0.5 align-middle', className)}
      aria-label={parts.map((p) => resolveInputGlyph(p, style).ariaLabel).join(' plus ')}
    >
      {parts.map((part, idx) => {
        const glyph = resolveInputGlyph(part, style);
        const shapeClass =
          glyph.kind === 'button' && glyph.accentClass
            ? 'rounded-full px-1.5 min-w-5 justify-center'
            : glyph.kind === 'bumper'
              ? 'rounded-md px-1.5'
              : 'rounded px-1.5';
        return (
          <span key={`${part}-${idx}`} className="inline-flex items-center gap-0.5">
            {idx > 0 && (
              <span className="text-[10px] text-base-content/40" aria-hidden="true">
                +
              </span>
            )}
            <kbd
              className={cn(
                'inline-flex h-5 items-center border border-base-content/20 bg-base-200 font-mono text-[10px] font-semibold leading-none text-base-content',
                shapeClass,
                glyph.accentClass,
              )}
            >
              {glyph.label}
            </kbd>
          </span>
        );
      })}
    </span>
  );
}
