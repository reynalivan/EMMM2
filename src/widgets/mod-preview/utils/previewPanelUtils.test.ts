import { describe, expect, it } from 'vitest';
import {
  buildKeyBindSections,
  canonicalizeKeyBinding,
  getConflictingKeys,
  getRawFallbackIniFiles,
  shouldLoadGalleryImage,
  toFieldValueMap,
  toIniWritePayload,
  validateIniDraftValue,
} from './previewPanelUtils';

describe('previewPanelUtils', () => {
  it('loads current and adjacent gallery images including wrap-around', () => {
    expect(shouldLoadGalleryImage(0, 0, 5)).toBe(true);
    expect(shouldLoadGalleryImage(1, 0, 5)).toBe(true);
    expect(shouldLoadGalleryImage(4, 0, 5)).toBe(true);
    expect(shouldLoadGalleryImage(3, 0, 5)).toBe(false);
  });

  it('validates ini draft values', () => {
    expect(validateIniDraftValue('')).toBe('Value cannot be empty.');
    expect(validateIniDraftValue('line1\nline2')).toBe('Value must be a single line.');
    expect(validateIniDraftValue('1')).toBeNull();
  });

  it('builds key bind sections with editable key/back and assignments', () => {
    const sections = buildKeyBindSections([
      {
        fileName: 'config.ini',
        document: {
          source_hash: 'source-1',
          mode: 'Structured',
          raw_lines: ['[KeySwap]', 'key = v', 'back = b', '$active = 1', '$swapvar = 2'],
          variables: [],
          key_bindings: [
            {
              section_name: 'KeySwap',
              key: 'v',
              back: 'b',
              key_line_idx: 1,
              back_line_idx: 2,
            },
          ],
        },
      },
    ]);

    expect(sections).toHaveLength(1);
    expect(sections[0].fileName).toBe('config.ini');
    expect(sections[0].sections).toHaveLength(1);
    expect(sections[0].sections[0].sectionName).toBe('KeySwap');
    expect(sections[0].sections[0].fields.map((field) => field.label)).toEqual([
      'key',
      'back',
      '$active',
      '$swapvar',
    ]);
  });

  it('creates write payload grouped by file and reports field errors', () => {
    const fields = [
      {
        id: 'config.ini:KeySwap:key:1',
        fileName: 'config.ini',
        sectionName: 'KeySwap',
        lineIdx: 1,
        label: 'key',
        prefix: 'key =',
        value: 'v',
        sourceHash: 'source-1',
      },
      {
        id: 'config.ini:KeySwap:assign:3',
        fileName: 'config.ini',
        sectionName: 'KeySwap',
        lineIdx: 3,
        label: '$active',
        prefix: '$active =',
        value: '1',
        sourceHash: 'source-1',
      },
    ];

    const initial = toFieldValueMap(fields);
    const draft = {
      ...initial,
      'config.ini:KeySwap:key:1': '',
      'config.ini:KeySwap:assign:3': '2',
    };

    const payloadEmpty = toIniWritePayload(fields, draft, initial);

    expect(payloadEmpty.fieldErrors).toEqual({
      'config.ini:KeySwap:key:1': 'Value cannot be empty.',
    });
    expect(payloadEmpty.updatesByFile).toEqual({
      'config.ini': [{ line_idx: 3, content: '$active = 2' }],
    });

    const draftWithInvalidKey = {
      ...initial,
      'config.ini:KeySwap:key:1': 'INVALID_KEY',
    };

    const payloadInvalidKey = toIniWritePayload(fields, draftWithInvalidKey, initial);
    expect(payloadInvalidKey.fieldErrors).toEqual({
      'config.ini:KeySwap:key:1': 'Invalid key token: "INVALID_KEY".',
    });
  });

  it('canonicalizes bindings and detects conflicts across aliases, back fields, and multi-file sections', () => {
    expect(canonicalizeKeyBinding('ctrl alt VK_F1')).toBe('alt ctrl F1');
    expect(canonicalizeKeyBinding('NO_MODIFIERS+F1')).toBe('no_alt no_ctrl no_shift F1');

    const sections = buildKeyBindSections([
      {
        fileName: 'a.ini',
        document: {
          source_hash: 'h1',
          mode: 'Structured',
          raw_lines: ['[KeySwap]', 'key = ctrl alt VK_F1', 'back = b'],
          variables: [],
          key_bindings: [
            {
              section_name: 'KeySwap',
              key: 'ctrl alt VK_F1',
              back: 'b',
              key_line_idx: 1,
              back_line_idx: 2,
            },
          ],
        },
      },
      {
        fileName: 'b.ini',
        document: {
          source_hash: 'h2',
          mode: 'Structured',
          raw_lines: ['[KeySwap]', 'key = ALT+CTRL+F1', 'back = B'],
          variables: [],
          key_bindings: [
            {
              section_name: 'KeySwap',
              key: 'ALT+CTRL+F1',
              back: 'B',
              key_line_idx: 1,
              back_line_idx: 2,
            },
          ],
        },
      },
    ]);

    const conflicts = getConflictingKeys(sections, {});
    expect(conflicts.has('alt ctrl F1')).toBe(true);
    expect(conflicts.has('B')).toBe(true);
  });

  it('collects RawFallback ini filenames cleanly', () => {
    expect(
      getRawFallbackIniFiles([
        {
          fileName: 'ok.ini',
          document: {
            source_hash: 'h1',
            mode: 'Structured',
            raw_lines: [],
            variables: [],
            key_bindings: [],
          },
        },
        {
          fileName: 'Citlali.ini',
          document: {
            source_hash: 'h2',
            mode: 'RawFallback',
            raw_lines: [],
            variables: [],
            key_bindings: [],
          },
        },
      ]),
    ).toEqual(['Citlali.ini']);
  });
});
