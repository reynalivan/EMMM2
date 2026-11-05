import { describe, expect, it } from 'vitest';
import { formatWindowsPath } from './windowsPath';

describe('formatWindowsPath', () => {
  it('uses standard Windows separators', () => {
    expect(formatWindowsPath('C:/Games/Example.exe')).toBe('C:\\Games\\Example.exe');
  });

  it('removes the extended path prefix from drive paths', () => {
    expect(formatWindowsPath('\\\\?\\E:\\Games\\Example.exe')).toBe('E:\\Games\\Example.exe');
  });

  it('preserves UNC paths while removing the extended UNC prefix', () => {
    expect(formatWindowsPath('\\\\?\\UNC\\server\\share\\Example.exe')).toBe(
      '\\\\server\\share\\Example.exe',
    );
  });
});
