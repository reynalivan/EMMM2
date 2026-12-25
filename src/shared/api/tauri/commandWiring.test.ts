import { readFileSync, readdirSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

const REPO_ROOT = resolve(process.cwd());
const SRC_ROOT = join(REPO_ROOT, 'src');
const BINDINGS_GEN_PATH = join(SRC_ROOT, 'shared/api/tauri/bindings.gen.ts');

// Commands intentionally retained for E2E/MCP/diagnostic coverage with no UI caller.
const E2E_ONLY_COMMANDS = new Set<string>([
  'detectConflictsInFolderCmd',
  'listImportBatches',
  'getCategoryCountsCmd',
  'getModFolderSizeBytes',
  'detectBlenderPathCmd',
  'openModInBlenderCmd',
  'previewImportLibraryReadiness',
]);

function walkSourceFiles(dir: string): string[] {
  const results: string[] = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) {
      results.push(...walkSourceFiles(full));
      continue;
    }
    if (!/\.(ts|tsx|js|jsx|mts|mjs)$/.test(entry.name)) continue;
    results.push(full);
  }
  return results;
}

function parseGeneratedCommandNames(): string[] {
  const content = readFileSync(BINDINGS_GEN_PATH, 'utf8');
  const names: string[] = [];
  let inCommands = false;
  for (const line of content.split(/\r?\n/)) {
    if (line.startsWith('export const commands = {')) {
      inCommands = true;
      continue;
    }
    if (inCommands && line.startsWith('};')) break;
    if (!inCommands) continue;
    const match = line.match(/^async\s+([A-Za-z0-9_]+)\s*\(/);
    if (match) names.push(match[1]);
  }
  return names;
}

function loadProductionSources(): string {
  const chunks: string[] = [];
  for (const file of walkSourceFiles(SRC_ROOT)) {
    const rel = relative(REPO_ROOT, file).replace(/\\/g, '/');
    if (rel === 'src/shared/api/tauri/bindings.gen.ts') continue;
    if (rel.startsWith('src/demo/')) continue;
    if (/\.(test|spec)\.(ts|tsx|js|jsx)$/.test(rel)) continue;
    chunks.push(readFileSync(file, 'utf8'));
  }
  return chunks.join('\n');
}

describe('Tauri command wiring drift guard', () => {
  it('ensures every generated command has a production caller or is explicitly allowlisted', () => {
    const commands = parseGeneratedCommandNames();
    expect(commands.length).toBeGreaterThan(0);
    const prodText = loadProductionSources();

    const unwired = commands.filter(
      (name) => !new RegExp(`\\b${name}\\b`).test(prodText) && !E2E_ONLY_COMMANDS.has(name),
    );
    expect(unwired, `Unwired backend commands: ${unwired.join(', ')}`).toEqual([]);

    const staleAllowlist = [...E2E_ONLY_COMMANDS].filter(
      (name) => !commands.includes(name) || new RegExp(`\\b${name}\\b`).test(prodText),
    );
    expect(
      staleAllowlist,
      `Stale E2E_ONLY_COMMANDS entries (removed or now wired): ${staleAllowlist.join(', ')}`,
    ).toEqual([]);
  });
});
