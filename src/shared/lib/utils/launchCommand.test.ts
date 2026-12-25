import { describe, expect, it } from 'vitest';
import { parseLauncherCommandInput } from './launchCommand';

describe('parseLauncherCommandInput', () => {
  it('splits quoted executable path and trailing arguments', () => {
    expect(
      parseLauncherCommandInput('"C:\\Program Files\\XXMI\\XXMI Launcher.exe" --nogui --xxmi GIMI'),
    ).toEqual({
      path: 'C:\\Program Files\\XXMI\\XXMI Launcher.exe',
      args: '--nogui --xxmi GIMI',
    });
  });

  it('splits unquoted shortcut or batch target and arguments', () => {
    expect(parseLauncherCommandInput('D:\\Shortcuts\\Quick GIMI.lnk --fullscreen')).toEqual({
      path: 'D:\\Shortcuts\\Quick GIMI.lnk',
      args: '--fullscreen',
    });
  });

  it('unwraps quoted path without trailing args', () => {
    expect(parseLauncherCommandInput('"E:\\XXMI\\GIMI Quickstart.lnk"')).toEqual({
      path: 'E:\\XXMI\\GIMI Quickstart.lnk',
      args: null,
    });
  });

  it('returns trimmed path and null args for empty or plain path', () => {
    expect(parseLauncherCommandInput('   ')).toEqual({ path: '', args: null });
    expect(parseLauncherCommandInput('E:/XXMI/launcher.bat')).toEqual({
      path: 'E:/XXMI/launcher.bat',
      args: null,
    });
  });
});
