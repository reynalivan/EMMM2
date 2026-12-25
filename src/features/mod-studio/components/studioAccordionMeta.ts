import {
  Droplets,
  HeartPulse,
  KeyRound,
  LayoutGrid,
  Palette,
  PersonStanding,
  Sparkles,
} from 'lucide-react';
import type { StudioTab } from './studioConstants';

export const ACCORDION_META: Record<
  StudioTab,
  { labelKey: string; accentClass: string; Icon: typeof Sparkles }
> = {
  looks: {
    labelKey: 'glossy_skin.tab_looks',
    accentClass: 'text-primary',
    Icon: LayoutGrid,
  },
  skin: {
    labelKey: 'glossy_skin.tab_skin',
    accentClass: 'text-primary',
    Icon: Sparkles,
  },
  wet_cloth: {
    labelKey: 'glossy_skin.tab_wet_cloth',
    accentClass: 'text-info',
    Icon: Droplets,
  },
  recolor: {
    labelKey: 'glossy_skin.tab_recolor',
    accentClass: 'text-secondary',
    Icon: Palette,
  },
  body_shape: {
    labelKey: 'glossy_skin.tab_body_shape',
    accentClass: 'text-accent',
    Icon: PersonStanding,
  },
  parts_keys: {
    labelKey: 'glossy_skin.tab_parts_keys',
    accentClass: 'text-warning',
    Icon: KeyRound,
  },
  fix_tools: {
    labelKey: 'glossy_skin.tab_fix_tools',
    accentClass: 'text-success',
    Icon: HeartPulse,
  },
};
