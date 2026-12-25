const KNOWN_ISSUE_CODE_KEYS = new Set([
  'missing_library_dependency',
  'duplicate_library_namespace',
  'duplicate_library_copy',
  'library_bundled_in_mod',
  'core_importer_namespace_shadow',
  'duplicate_mod_namespace',
  'path_too_long',
  'resource_missing',
  'orphan_asset',
  'retexture_no_geometry',
  'missing_orfix_hint',
  'deprecated_help_ini',
  'ini_syntax_error',
  'condition_unbalanced',
  'condition_order',
  'missing_commandlist_target',
  'ini_unreadable',
  'ini_encoding_error',
  'ini_too_large',
  'ini_empty',
  'asset_corrupt',
  'invalid_hash',
  'missing_mod_ini',
]);

export function resolveModHealthIssueTranslationCode(code: string): string | null {
  if (code === 'duplicate_library_copy') {
    return 'duplicate_library_namespace';
  }
  return KNOWN_ISSUE_CODE_KEYS.has(code) ? code : null;
}
