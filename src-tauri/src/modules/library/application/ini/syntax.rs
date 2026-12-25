//! Shared 3DMigoto INI lexical helpers and `tree-sitter-migoto` AST syntax diagnostics.
//!
//! 3DMigoto treats `;` as the comment delimiter (except when used as a literal
//! keybind value on `key =` / `back =` lines) and does NOT treat `#` as a comment.

use std::collections::HashSet;

use tree_sitter::{Node, Parser};

const MAX_DIAGNOSTICS_PER_FILE: usize = 25;
const MAX_SNIPPET_CHARS: usize = 80;
const MAX_HIGHLIGHT_TOKENS: usize = 4_000;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum IniHighlightKind {
    Comment,
    Section,
    Keyword,
    Variable,
    String,
    Number,
    Operator,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct IniHighlightTokenDto {
    #[specta(type = f64)]
    pub start: usize,
    #[specta(type = f64)]
    pub end: usize,
    pub kind: IniHighlightKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IniSyntaxDiagnostic {
    pub line: u64,
    pub column: u64,
    pub message: String,
}

/// Strips trailing 3DMigoto `;` comments while preserving literal `;` keybindings
/// on `key =` / `back =` lines and never treating `#` as a comment.
pub fn strip_3dmigoto_comment(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "";
    }
    if trimmed.starts_with(';') {
        return "";
    }
    if let Some((lhs, _)) = trimmed.split_once('=') {
        let lhs_trim = lhs.trim();
        if lhs_trim.eq_ignore_ascii_case("key") || lhs_trim.eq_ignore_ascii_case("back") {
            return strip_key_binding_comment(trimmed);
        }
    }
    trimmed.split(';').next().unwrap_or("").trim()
}

/// Splits a line into `(code_with_leading_ws, comment_suffix)` preserving exact byte
/// boundaries so `format!("{code}{comment}") == raw` holds on indented and UTF-8 lines.
pub fn split_3dmigoto_code_and_comment(raw: &str) -> (&str, &str) {
    let lead = raw.len() - raw.trim_start().len();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return (raw, "");
    }
    if trimmed.starts_with(';') {
        return (&raw[..lead], &raw[lead..]);
    }
    let code_trimmed = strip_3dmigoto_comment(raw);
    let end = lead + code_trimmed.len();
    (&raw[..end], &raw[end..])
}

fn strip_key_binding_comment(trimmed: &str) -> &str {
    let Some((_, rhs)) = trimmed.split_once('=') else {
        return trimmed;
    };
    let rhs_trim = rhs.trim_start();
    if rhs_trim.is_empty() || !rhs_trim.contains(';') {
        return trimmed;
    }
    let rhs_offset = trimmed.len() - rhs_trim.len();
    let keep_rhs = strip_key_rhs_comment(rhs_trim);
    let end = rhs_offset + keep_rhs.len();
    trimmed[..end].trim_end()
}

/// Strips a trailing `;` comment from the RHS value of a `key =` or `back =` line
/// while preserving literal `;` keybind tokens (e.g. `;`, `CTRL+;`, `no_ctrl ;`).
pub fn strip_key_rhs_comment(raw_rhs: &str) -> &str {
    let rhs = raw_rhs.trim();
    if let Some(after_leading) = rhs.strip_prefix(';') {
        if after_leading.is_empty() || after_leading.trim_start().starts_with(';') {
            return ";";
        }
        if let Some(ws_idx) = rhs[1..].find(char::is_whitespace) {
            return rhs[..=ws_idx].trim();
        }
        return rhs;
    }
    for (idx, ch) in rhs.char_indices() {
        if ch != ';' {
            continue;
        }
        let prev_raw = &rhs[..idx];
        let prev_non_ws = prev_raw.trim_end();
        let after_semi = &rhs[idx + 1..];
        let looks_like_key_token = prev_non_ws.ends_with('+')
            || (prev_raw.ends_with(char::is_whitespace)
                && (after_semi.trim().is_empty() || after_semi.trim_start().starts_with(';')));
        if looks_like_key_token {
            if after_semi.trim().is_empty() || after_semi.trim_start().starts_with(';') {
                return rhs[..=idx].trim();
            }
            continue;
        }
        return prev_non_ws;
    }
    rhs
}

/// Extracts a `[SectionName]` header name, permitting trailing `;` comments.
pub fn extract_section_header(raw: &str) -> Option<&str> {
    let code = strip_3dmigoto_comment(raw);
    let rest = code.strip_prefix('[')?;
    let name = rest.strip_suffix(']')?.trim();
    (!name.is_empty() && !name.contains(['[', ']'])).then_some(name)
}

/// Runs `tree-sitter-migoto` over `source` and returns bounded syntax diagnostics
/// for `ERROR` / `MISSING` AST nodes.
pub fn parse_syntax_diagnostics(source: &str) -> Vec<IniSyntaxDiagnostic> {
    let mut parser = Parser::new();
    let language: tree_sitter::Language = tree_sitter_migoto::LANGUAGE.into();
    if parser.set_language(&language).is_err() {
        return Vec::new();
    }
    let Some(tree) = parser.parse(source, None) else {
        return Vec::new();
    };
    let root = tree.root_node();
    if !root.has_error() {
        return Vec::new();
    }
    let mut diagnostics = Vec::new();
    let mut seen_lines = HashSet::new();
    collect_error_nodes(root, source, &mut seen_lines, &mut diagnostics);
    diagnostics
}

fn classify_highlight_kind(node: Node<'_>) -> Option<IniHighlightKind> {
    let kind = node.kind();
    if kind.contains("comment") {
        return Some(IniHighlightKind::Comment);
    }
    if kind.contains("section_header") || kind == "header" {
        return Some(IniHighlightKind::Section);
    }
    if kind.contains("variable") || kind == "identifier_variable" || kind == "ini_variable" {
        return Some(IniHighlightKind::Variable);
    }
    if kind.contains("string") || kind == "path" || kind == "filename" {
        return Some(IniHighlightKind::String);
    }
    if kind.contains("number") || kind == "float" || kind == "integer" || kind == "hex" {
        return Some(IniHighlightKind::Number);
    }
    if matches!(
        kind,
        "if" | "elif" | "else" | "endif" | "global" | "persist" | "local" | "locked" | "namespace"
    ) {
        return Some(IniHighlightKind::Keyword);
    }
    None
}

/// Tokenizes `source` with `tree-sitter-migoto` into non-overlapping byte-offset
/// highlight spans (bounded to `MAX_HIGHLIGHT_TOKENS`) for read-only UI preview.
pub fn highlight_ini_source(source: &str) -> Vec<IniHighlightTokenDto> {
    let mut parser = Parser::new();
    let language: tree_sitter::Language = tree_sitter_migoto::LANGUAGE.into();
    if parser.set_language(&language).is_err() {
        return Vec::new();
    }
    let Some(tree) = parser.parse(source, None) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    collect_highlight_tokens(tree.root_node(), &mut out);
    out
}

fn collect_highlight_tokens(node: Node<'_>, out: &mut Vec<IniHighlightTokenDto>) {
    if out.len() >= MAX_HIGHLIGHT_TOKENS {
        return;
    }
    if let Some(kind) = classify_highlight_kind(node) {
        let range = node.byte_range();
        if range.end > range.start {
            out.push(IniHighlightTokenDto {
                start: range.start,
                end: range.end,
                kind,
            });
            return;
        }
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if out.len() >= MAX_HIGHLIGHT_TOKENS {
            break;
        }
        collect_highlight_tokens(child, out);
    }
}

fn collect_error_nodes(
    node: Node<'_>,
    source: &str,
    seen_lines: &mut HashSet<u64>,
    out: &mut Vec<IniSyntaxDiagnostic>,
) {
    if out.len() >= MAX_DIAGNOSTICS_PER_FILE || !node.has_error() {
        return;
    }
    if node.is_error() || node.is_missing() {
        let pos = node.start_position();
        let line = (pos.row + 1) as u64;
        if seen_lines.insert(line) {
            let line_text = source.lines().nth(pos.row).unwrap_or("").trim();
            let snippet: String = line_text.chars().take(MAX_SNIPPET_CHARS).collect();
            let message = if node.is_missing() {
                format!("Syntax error: missing {} near `{snippet}`", node.kind())
            } else {
                format!("Syntax error near `{snippet}`")
            };
            out.push(IniSyntaxDiagnostic {
                line,
                column: (pos.column + 1) as u64,
                message,
            });
        }
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if out.len() >= MAX_DIAGNOSTICS_PER_FILE {
            break;
        }
        if child.has_error() || child.is_missing() {
            collect_error_nodes(child, source, seen_lines, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_comment_preserves_hash_and_semicolon_keybind() {
        assert_eq!(
            strip_3dmigoto_comment("hash = abcd1234 ; comment"),
            "hash = abcd1234"
        );
        assert_eq!(strip_3dmigoto_comment("; full line comment"), "");
        assert_eq!(
            strip_3dmigoto_comment("post run = CommandList\\Foo\\Bar # not a comment"),
            "post run = CommandList\\Foo\\Bar # not a comment"
        );
        assert_eq!(strip_3dmigoto_comment("key = ;"), "key = ;");
        assert_eq!(
            strip_3dmigoto_comment("key = CTRL + ; ; toggle"),
            "key = CTRL + ;"
        );
        assert_eq!(
            strip_3dmigoto_comment("key = no_ctrl no_Shift no_alt ;"),
            "key = no_ctrl no_Shift no_alt ;"
        );
        assert_eq!(strip_3dmigoto_comment("key = V ; toggle"), "key = V");
    }

    #[test]
    fn extract_section_header_allows_inline_comment() {
        assert_eq!(
            extract_section_header("[TextureOverrideBody] ; main"),
            Some("TextureOverrideBody")
        );
        assert_eq!(extract_section_header("[KeySwap]"), Some("KeySwap"));
        assert_eq!(extract_section_header("[Broken"), None);
        assert_eq!(extract_section_header("[]"), None);
    }

    #[test]
    fn tree_sitter_flags_malformed_condition_and_passes_valid_ini() {
        let valid = "namespace = Demo\\Test\n[Constants]\nglobal persist $swapvar = 0\n\n[TextureOverrideBody]\nhash = deadbeef\nif $swapvar == 0\n  drawindexed = auto\nendif\n";
        assert!(parse_syntax_diagnostics(valid).is_empty());

        let broken = "[TextureOverrideBody]\nif $swapvar ==\n  drawindexed = auto\nendif\n";
        let diags = parse_syntax_diagnostics(broken);
        assert!(
            !diags.is_empty(),
            "expected syntax diagnostic for broken condition"
        );
        assert_eq!(diags[0].line, 2);
    }

    #[test]
    fn highlights_valid_ini_with_tree_sitter_tokens() {
        let sample =
            "; header comment\nnamespace = Demo\\Test\n[Constants]\nglobal persist $swapvar = 0\n";
        let tokens = highlight_ini_source(sample);
        assert!(!tokens.is_empty(), "expected tree-sitter highlight tokens");
        assert!(tokens.iter().any(|t| t.kind == IniHighlightKind::Comment));
    }

    #[test]
    fn split_3dmigoto_code_and_comment_preserves_indent_and_utf8_boundaries() {
        let indented = "    condition = $a == 1 ; toggle";
        assert_eq!(
            split_3dmigoto_code_and_comment(indented),
            ("    condition = $a == 1", " ; toggle")
        );

        let utf8 = "  condition = $x == 1 ; 日本語コメント";
        let (code, comment) = split_3dmigoto_code_and_comment(utf8);
        assert_eq!(format!("{code}{comment}"), utf8);
        assert_eq!(code, "  condition = $x == 1");

        let comment_only = "    ; indented comment";
        assert_eq!(
            split_3dmigoto_code_and_comment(comment_only),
            ("    ", "; indented comment")
        );

        let key_semi = "  key = CTRL + ; ; toggle";
        assert_eq!(
            split_3dmigoto_code_and_comment(key_semi),
            ("  key = CTRL + ;", " ; toggle")
        );
    }
}
