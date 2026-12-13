import { describe, expect, it } from 'vitest';
import { classifyDroppedPaths } from './dropClassification';

describe('classifyDroppedPaths', () => {
  it('classifies folders with dots in parent directories, archives, images, inis, and unsupported files', () => {
    const result = classifyDroppedPaths([
      'E:/Mods.v2/CharacterFolder',
      'E:\\Downloads\\pack.7z',
      'E:/Downloads/preview.WEBP',
      'E:/Mods/Char/mod.ini',
      'E:/Downloads/readme.txt',
    ]);

    expect(result).toEqual({
      folders: ['E:/Mods.v2/CharacterFolder'],
      archives: ['E:\\Downloads\\pack.7z'],
      images: ['E:/Downloads/preview.WEBP'],
      iniFiles: ['E:/Mods/Char/mod.ini'],
      unsupported: ['E:/Downloads/readme.txt'],
    });
  });
});
