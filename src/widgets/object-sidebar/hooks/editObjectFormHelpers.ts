import { z } from 'zod';
import type { ModFolder, ModInfo, ObjectSummary } from '@/entities/game-object';
import type { GameObject } from '../../../shared/api/tauri/bindings';

export const schema = z
  .object({
    name: z.string().min(1, 'Name is required'),
    object_type: z.string().min(1, 'Category is required'),
    randomizer_mode: z.enum(['default', 'exclusive', 'additive']),
    sub_category: z.string().optional().nullable(),
    is_safe: z.boolean(),
    is_auto_sync: z.boolean(),
    metadata: z.record(z.string(), z.unknown()).optional(),
    tags: z.array(z.string()).optional(),
    hash_db: z.string().optional().nullable(),
    custom_skins: z.string().optional().nullable(),
    has_custom_skin: z.boolean().optional(),
    custom_skin: z
      .object({
        name: z.string().optional(),
        aliases: z.array(z.string()).optional(),
        thumbnail_skin_path: z.string().optional(),
        rarity: z.string().optional(),
      })
      .optional(),
  })
  .superRefine((data, ctx) => {
    if (data.has_custom_skin) {
      if (!data.custom_skin?.name || data.custom_skin.name.trim().length === 0) {
        ctx.addIssue({
          code: z.ZodIssueCode.custom,
          message: 'Skin name required',
          path: ['custom_skin', 'name'],
        });
      }
    }
  });

export type EditObjectFormData = z.infer<typeof schema>;

export const DEFAULT_EDIT_OBJECT_VALUES: EditObjectFormData = {
  name: '',
  object_type: '',
  randomizer_mode: 'default',
  sub_category: '',
  is_safe: true,
  is_auto_sync: false,
  metadata: {},
  tags: [],
  hash_db: null,
  custom_skins: null,
  has_custom_skin: false,
  custom_skin: { name: '', aliases: [], thumbnail_skin_path: '', rarity: '' },
};

export type EditObjectFullDetails =
  | { type: 'folder'; data: ModInfo | null }
  | { type: 'object'; data: GameObject | null }
  | null
  | undefined;

export function buildEditObjectFormDefaults(
  object: ObjectSummary | ModFolder,
  fullDetails: EditObjectFullDetails,
  isFolder: boolean,
  isObject: boolean,
): EditObjectFormData {
  const defaultName = isFolder ? (object as ModFolder).name : (object as ObjectSummary).name;
  let defaultType = '';
  let defaultRandomizerMode: 'default' | 'exclusive' | 'additive' = 'default';
  const defaultSafe = isFolder ? (object as ModFolder).is_safe : true;
  let defaultAutoSync: boolean;
  let defaultMeta: Record<string, unknown> = {};
  let defaultTags: string[] = [];
  let defaultHashDb: string | null = null;
  let defaultCustomSkins: string | null = null;
  let defaultCustomSkin:
    | {
        name: string;
        aliases?: string[];
        thumbnail_skin_path?: string;
        rarity?: string;
      }
    | undefined = undefined;
  let defaultHasCustomSkin = false;

  if (fullDetails?.type === 'folder' && fullDetails.data) {
    const info = fullDetails.data;
    defaultAutoSync = info.is_auto_sync ?? false;
    if (info.metadata) {
      defaultMeta = info.metadata as Record<string, unknown>;
      if (defaultMeta.custom_skin) {
        defaultCustomSkin = defaultMeta.custom_skin as unknown as NonNullable<
          typeof defaultCustomSkin
        >;
        defaultHasCustomSkin = true;
      }
    }
  } else if (fullDetails?.type === 'object' && fullDetails.data) {
    const obj = fullDetails.data;
    defaultType = obj.object_type;
    defaultRandomizerMode = obj.randomizer_mode ?? 'default';
    defaultAutoSync = obj.is_auto_sync;
    try {
      if (typeof obj.metadata === 'string') {
        defaultMeta = JSON.parse(obj.metadata);
      } else {
        defaultMeta = (obj.metadata as Record<string, unknown>) || {};
      }
      if (defaultMeta.custom_skin) {
        defaultCustomSkin = defaultMeta.custom_skin as unknown as NonNullable<
          typeof defaultCustomSkin
        >;
        defaultHasCustomSkin = true;
      }
    } catch {
      // Ignore JSON parse error
    }
    try {
      if (obj.tags) {
        const parsedTags = typeof obj.tags === 'string' ? JSON.parse(obj.tags) : obj.tags;
        if (Array.isArray(parsedTags)) {
          defaultTags = parsedTags.map(String);
        }
      }
    } catch {
      // Ignore JSON parse error
    }
    defaultHashDb = obj.hash_db ? JSON.stringify(obj.hash_db, null, 2) : null;
    defaultCustomSkins = obj.custom_skins ? JSON.stringify(obj.custom_skins, null, 2) : null;
  } else {
    defaultType = isObject ? (object as ObjectSummary).object_type : '';
    defaultAutoSync = isObject ? (object as ObjectSummary).is_auto_sync : false;
    if (isObject) {
      const objSum = object as ObjectSummary;
      defaultHashDb = objSum.hash_db ? JSON.stringify(objSum.hash_db, null, 2) : null;
      defaultCustomSkins = objSum.custom_skins
        ? JSON.stringify(objSum.custom_skins, null, 2)
        : null;
      if (objSum.tags) {
        try {
          const parsedTags = JSON.parse(objSum.tags);
          if (Array.isArray(parsedTags)) defaultTags = parsedTags.map(String);
        } catch {
          // Ignore JSON parse error
        }
      }
    }
  }

  return {
    name: defaultName,
    object_type: defaultType,
    randomizer_mode: defaultRandomizerMode,
    sub_category: isObject ? (object as ObjectSummary).sub_category : '',
    is_safe: defaultSafe,
    is_auto_sync: defaultAutoSync,
    hash_db: defaultHashDb,
    custom_skins: defaultCustomSkins,
    metadata: defaultMeta,
    tags: defaultTags,
    has_custom_skin: defaultHasCustomSkin,
    custom_skin: defaultCustomSkin || {
      name: '',
      aliases: [],
      thumbnail_skin_path: '',
      rarity: '',
    },
  };
}

export function buildEditMetadataPayloads(data: EditObjectFormData): {
  finalMeta: Record<string, unknown>;
  metaStrings: Record<string, string>;
} {
  const finalMeta = data.metadata ? { ...data.metadata } : {};
  if (data.has_custom_skin && data.custom_skin?.name) {
    finalMeta.custom_skin = data.custom_skin;
  } else {
    delete finalMeta.custom_skin;
  }

  const metaStrings: Record<string, string> = {};
  Object.entries(finalMeta).forEach(([k, v]) => {
    if (k === 'custom_skin' || v === undefined || v === null) return;
    metaStrings[k] = typeof v === 'object' ? JSON.stringify(v) : String(v);
  });

  return { finalMeta, metaStrings };
}
