const LAUNCH_TARGET_WITH_ARGS_RE = /^(?:"([^"]+)"|'([^']+)'|(.+?\.(?:exe|lnk|bat|cmd)))\s+(.+)$/i;
const QUOTED_ONLY_RE = /^"([^"]+)"$|^'([^']+)'$/;

/**
 * Splits a pasted shortcut/command-line string (e.g.
 * `"C:\XXMI\XXMI Launcher.exe" --nogui --xxmi GIMI`) into its executable or
 * shortcut path plus trailing CLI arguments.
 */
export function parseLauncherCommandInput(raw: string): { path: string; args: string | null } {
  const trimmed = raw.trim();
  if (!trimmed) return { path: '', args: null };

  const withArgs = LAUNCH_TARGET_WITH_ARGS_RE.exec(trimmed);
  if (withArgs) {
    const target = (withArgs[1] ?? withArgs[2] ?? withArgs[3] ?? '').trim();
    const args = (withArgs[4] ?? '').trim();
    if (target) {
      return { path: target, args: args.length > 0 ? args : null };
    }
  }

  const quotedOnly = QUOTED_ONLY_RE.exec(trimmed);
  if (quotedOnly) {
    return { path: (quotedOnly[1] ?? quotedOnly[2] ?? '').trim(), args: null };
  }

  return { path: trimmed, args: null };
}
