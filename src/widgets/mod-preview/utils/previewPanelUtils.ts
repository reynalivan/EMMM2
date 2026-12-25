import { canonicalize3dmigotoBinding } from '@/shared/lib/keybindLabels';
import { validateKeyBinding } from '@/shared/ui/keybind';

export interface IniVariableLike {
  qualifier: string | null;
  name: string;
  value: string;
  line_idx: number;
}

export interface KeyBindingLike {
  section_name: string;
  key: string | null;
  back: string | null;
  key_line_idx: number | null;
  back_line_idx: number | null;
}

export interface IniDocumentLike {
  source_hash: string;
  raw_lines: string[];
  mode: 'Structured' | 'RawFallback';
  variables: IniVariableLike[];
  key_bindings: KeyBindingLike[];
}

export interface KeyBindEditableField {
  id: string;
  fileName: string;
  sectionName: string;
  lineIdx: number;
  label: string;
  prefix: string;
  value: string;
  sourceHash: string;
}

export interface KeyBindSectionGroup {
  id: string; // usually the fileName
  fileName: string;
  sections: {
    sectionName: string;
    fields: KeyBindEditableField[];
  }[];
  rangeLabel: string;
}

export interface IniWritePayload {
  updatesByFile: Record<string, { line_idx: number; content: string }[]>;
  fieldErrors: Record<string, string>;
}

function isKeySection(sectionName: string): boolean {
  return sectionName.toLowerCase().startsWith('key');
}

function buildSectionByLine(rawLines: string[]): Map<number, string> {
  const sectionByLine = new Map<number, string>();
  let currentSection = 'Global';

  for (let index = 0; index < rawLines.length; index += 1) {
    const line = rawLines[index]?.trim() ?? '';
    const sectionMatch = line.match(/^\s*\[([^\]]+)\]\s*$/);
    if (sectionMatch) {
      currentSection = sectionMatch[1].trim();
    }
    sectionByLine.set(index, currentSection);
  }

  return sectionByLine;
}

export function shouldLoadGalleryImage(
  index: number,
  currentIndex: number,
  total: number,
): boolean {
  if (total <= 0 || index < 0 || index >= total) {
    return false;
  }

  if (Math.abs(index - currentIndex) <= 1) {
    return true;
  }

  return (currentIndex === 0 && index === total - 1) || (currentIndex === total - 1 && index === 0);
}

export function validateIniDraftValue(value: string): string | null {
  if (!value.trim()) {
    return 'Value cannot be empty.';
  }

  if (value.includes('\n') || value.includes('\r')) {
    return 'Value must be a single line.';
  }

  return null;
}

export function getRawFallbackIniFiles(
  documents: ReadonlyArray<{ fileName: string; document: IniDocumentLike | null | undefined }>,
): string[] {
  return documents
    .filter((entry) => entry.document?.mode === 'RawFallback')
    .map((entry) => entry.fileName);
}

export function buildKeyBindSections(
  documents: Array<{ fileName: string; document: IniDocumentLike | null | undefined }>,
): KeyBindSectionGroup[] {
  const groups: KeyBindSectionGroup[] = [];

  for (const entry of documents) {
    const document = entry.document;
    if (!document || document.mode !== 'Structured') {
      continue;
    }

    const sectionByLine = buildSectionByLine(document.raw_lines);
    const groupsBySection = new Map<string, KeyBindEditableField[]>();

    const pushField = (sectionName: string, field: KeyBindEditableField) => {
      const bucket = groupsBySection.get(sectionName);
      if (bucket) {
        bucket.push(field);
        return;
      }
      groupsBySection.set(sectionName, [field]);
    };

    for (const binding of document.key_bindings) {
      if (!isKeySection(binding.section_name)) {
        continue;
      }

      if (binding.key_line_idx !== null && binding.key !== null) {
        pushField(binding.section_name, {
          id: `${entry.fileName}:${binding.section_name}:key:${binding.key_line_idx}`,
          fileName: entry.fileName,
          sectionName: binding.section_name,
          lineIdx: binding.key_line_idx,
          label: 'key',
          prefix: 'key =',
          value: binding.key,
          sourceHash: document.source_hash,
        });
      }

      if (binding.back_line_idx !== null && binding.back !== null) {
        pushField(binding.section_name, {
          id: `${entry.fileName}:${binding.section_name}:back:${binding.back_line_idx}`,
          fileName: entry.fileName,
          sectionName: binding.section_name,
          lineIdx: binding.back_line_idx,
          label: 'back',
          prefix: 'back =',
          value: binding.back,
          sourceHash: document.source_hash,
        });
      }
    }

    for (let lineIdx = 0; lineIdx < document.raw_lines.length; lineIdx += 1) {
      const sectionName = sectionByLine.get(lineIdx) ?? 'Global';
      if (!isKeySection(sectionName)) {
        continue;
      }

      const line = document.raw_lines[lineIdx];
      const assignMatch = line.match(/^\s*([A-Za-z_$][A-Za-z0-9_.$]*)\s*=\s*([^\r\n]+)$/);
      if (!assignMatch) {
        continue;
      }

      const left = assignMatch[1].trim();
      const rawRight = assignMatch[2].split('#')[0]?.trim() ?? '';
      const semiIdx = rawRight.indexOf(';');
      const right = (semiIdx >= 0 ? rawRight.slice(0, semiIdx) : rawRight).trim();
      if (!right) {
        continue;
      }
      const lowerLeft = left.toLowerCase();
      if (lowerLeft === 'key' || lowerLeft === 'back') {
        continue;
      }

      pushField(sectionName, {
        id: `${entry.fileName}:${sectionName}:assign:${lineIdx}`,
        fileName: entry.fileName,
        sectionName,
        lineIdx,
        label: left,
        prefix: `${left} =`,
        value: right,
        sourceHash: document.source_hash,
      });
    }

    // Re-structure the groups for this document by `fileName`
    const fileSections: { sectionName: string; fields: KeyBindEditableField[] }[] = [];
    let totalKeysInFile = 0;

    for (const [sectionName, fields] of groupsBySection.entries()) {
      const sortedFields = [...fields].sort((a, b) => a.lineIdx - b.lineIdx);
      fileSections.push({
        sectionName,
        fields: sortedFields,
      });
      totalKeysInFile += sortedFields.filter((f) => f.label === 'key').length;
    }

    // Sort sections alphabetically within the file
    fileSections.sort((a, b) =>
      a.sectionName.localeCompare(b.sectionName, undefined, { sensitivity: 'base' }),
    );

    if (fileSections.length > 0) {
      groups.push({
        id: entry.fileName, // The ID of the group is the file name
        fileName: entry.fileName,
        sections: fileSections,
        rangeLabel:
          totalKeysInFile === 0
            ? '0 keys'
            : totalKeysInFile === 1
              ? '1 key'
              : `${totalKeysInFile} keys`,
      });
    }
  }

  return groups.sort((a, b) => {
    return a.fileName.localeCompare(b.fileName, undefined, { sensitivity: 'base' });
  });
}

export function toFieldValueMap(fields: KeyBindEditableField[]): Record<string, string> {
  return fields.reduce<Record<string, string>>((acc, field) => {
    acc[field.id] = field.value;
    return acc;
  }, {});
}

export function toIniWritePayload(
  fields: KeyBindEditableField[],
  draftByField: Record<string, string>,
  initialByField: Record<string, string>,
): IniWritePayload {
  const fieldErrors: Record<string, string> = {};
  const updatesByFile: Record<string, { line_idx: number; content: string }[]> = {};

  for (const field of fields) {
    const draft = draftByField[field.id] ?? '';
    const initial = initialByField[field.id] ?? '';
    if (draft === initial) {
      continue;
    }

    const error = validateIniDraftValue(draft);
    if (error) {
      fieldErrors[field.id] = error;
      continue;
    }

    // Key/back fields require keybinding-specific validation
    if (field.label === 'key' || field.label === 'back') {
      const kbError = validateKeyBinding(draft);
      if (kbError) {
        fieldErrors[field.id] = kbError;
        continue;
      }
    }

    const updates = updatesByFile[field.fileName] ?? [];
    updates.push({
      line_idx: field.lineIdx,
      content: `${field.prefix} ${draft}`,
    });
    updatesByFile[field.fileName] = updates;
  }

  return {
    updatesByFile,
    fieldErrors,
  };
}

export function canonicalizeKeyBinding(value: string): string {
  return canonicalize3dmigotoBinding(value, { expandNoModifiers: true });
}

export function getConflictingKeys(
  keyBindSections: KeyBindSectionGroup[],
  draftByField: Record<string, string>,
): Set<string> {
  const ownersByCanonical = new Map<string, { owners: Set<string>; aliases: Set<string> }>();

  for (const group of keyBindSections) {
    for (const section of group.sections) {
      for (const field of section.fields) {
        if (field.label !== 'key' && field.label !== 'back') {
          continue;
        }
        const rawValue = draftByField[field.id] ?? field.value;
        const canonical = canonicalizeKeyBinding(rawValue);
        if (!canonical) {
          continue;
        }

        const entry = ownersByCanonical.get(canonical) ?? {
          owners: new Set<string>(),
          aliases: new Set<string>(),
        };
        entry.owners.add(`${group.fileName}\0${section.sectionName}\0${field.id}`);
        entry.aliases.add(rawValue.trim().toUpperCase());
        ownersByCanonical.set(canonical, entry);
      }
    }
  }

  const conflictingKeys = new Set<string>();
  for (const [canonical, { owners, aliases }] of ownersByCanonical.entries()) {
    if (owners.size > 1) {
      conflictingKeys.add(canonical);
      for (const alias of aliases) {
        conflictingKeys.add(alias);
      }
    }
  }

  return conflictingKeys;
}
