use super::super::types::{ModControl, ModControlKind, ModHealthIssue, ModHealthSeverity};
use super::{
    assignment, condition_directive, issue, normalize_resource_name, resource_identity,
    resource_reference_directive, strip_quotes, supports_semantic_controls, without_comment,
    IniField, IniFile, IniSection, ParsedIni, ResourceFileReference, ResourceSymbolReference,
    ScannedFile, RESOURCE_REFERENCE_RE,
};
use crate::modules::games::api::domain::models::GameType;
use crate::modules::library::application::ini::document::{
    parse_ini_document, IniReadMode, MAX_PARSEABLE_INI_BYTES,
};
use crate::modules::library::application::ini::syntax::{
    extract_section_header, parse_syntax_diagnostics,
};
use crate::modules::workspace::api::domain::normalizer::is_disabled_folder;
use crate::shared::errors::AppError;
use std::fs;
use std::path::{Component, Path};

pub(super) fn collect_ini_files(mod_root: &Path, files: &[ScannedFile]) -> Vec<IniFile> {
    files
        .iter()
        .filter(|file| is_ini_file(&file.absolute_path))
        .map(|file| IniFile {
            path: file.absolute_path.clone(),
            relative_path: file.relative_path.clone(),
            inactive: is_inactive_ini(mod_root, &file.absolute_path),
        })
        .collect()
}

fn is_ini_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("ini"))
        && !path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case("desktop.ini"))
}

fn is_inactive_ini(root: &Path, path: &Path) -> bool {
    let root_disabled = root
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(is_disabled_folder);
    let filename_disabled = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(is_disabled_folder);
    root_disabled
        || filename_disabled
        || path
            .strip_prefix(root)
            .ok()
            .into_iter()
            .flat_map(Path::components)
            .filter_map(|component| match component {
                Component::Normal(name) => name.to_str(),
                _ => None,
            })
            .any(is_disabled_folder)
}

pub(super) fn parse_ini_file(
    path: &Path,
    relative_file_path: &str,
    inactive: bool,
    game_type: GameType,
) -> Result<ParsedIni, AppError> {
    let metadata = fs::metadata(path).map_err(|error| {
        AppError::Io(format!(
            "Could not read INI metadata for {}: {error}",
            path.display()
        ))
    })?;
    if metadata.len() > MAX_PARSEABLE_INI_BYTES {
        let mut parsed = ParsedIni::default();
        parsed.issues.push(issue(
            ModHealthSeverity::Warning,
            "ini_too_large",
            "INI exceeds the safe analysis size limit and was not parsed",
            relative_file_path,
            None,
            None,
        ));
        return Ok(parsed);
    }
    let bytes = fs::read(path).map_err(|error| {
        AppError::Io(format!(
            "Could not read INI file {}: {error}",
            path.display()
        ))
    })?;
    let document = parse_ini_document(path, &bytes);
    let mut parsed = ParsedIni::default();
    if document.mode == IniReadMode::RawFallback {
        parsed.issues.push(issue(
            ModHealthSeverity::Warning,
            "ini_raw_fallback",
            "INI could not be safely parsed; showing raw-file diagnostics only",
            relative_file_path,
            None,
            None,
        ));
    }

    let namespace = document
        .raw_lines
        .iter()
        .map(|line| without_comment(line).trim())
        .take_while(|line| !line.starts_with('['))
        .filter_map(assignment)
        .filter(|(key, _)| key.eq_ignore_ascii_case("namespace"))
        .map(|(_, value)| value.replace('/', "\\").to_ascii_lowercase())
        .last()
        .unwrap_or_else(|| relative_file_path.replace('/', "\\").to_ascii_lowercase());
    let sections = collect_sections(&document.raw_lines, relative_file_path, &mut parsed.issues);
    inspect_missing_local_commandlist_targets(&sections, relative_file_path, &mut parsed.issues);
    for section in &sections {
        inspect_condition_structure(section, relative_file_path, &mut parsed.issues);
        if section.name.to_ascii_lowercase().starts_with("resource") {
            parsed.declared_resources.insert(resource_identity(
                &section.name,
                &namespace,
                inactive,
            ));
            collect_resource_file_references(section, relative_file_path, inactive, &mut parsed);
        }
        collect_resource_symbol_references(
            section,
            relative_file_path,
            &namespace,
            inactive,
            &mut parsed,
        );
        if !inactive && supports_semantic_controls(game_type) {
            collect_controls(section, relative_file_path, &mut parsed.controls);
        }
    }
    if !inactive {
        let joined = document.raw_lines.join("\n");
        for diag in parse_syntax_diagnostics(&joined) {
            parsed.issues.push(issue(
                ModHealthSeverity::Warning,
                "ini_syntax_error",
                &diag.message,
                relative_file_path,
                None,
                Some(diag.line),
            ));
        }
        parsed.active_lines = Some(document.raw_lines);
    }

    Ok(parsed)
}

pub(super) fn merge_parsed_ini(target: &mut ParsedIni, mut source: ParsedIni) {
    target.issues.append(&mut source.issues);
    target.declared_resources.extend(source.declared_resources);
    target.resource_files.append(&mut source.resource_files);
    target.resource_symbols.append(&mut source.resource_symbols);
    target.controls.append(&mut source.controls);
}

fn collect_sections(
    raw_lines: &[String],
    relative_file_path: &str,
    issues: &mut Vec<ModHealthIssue>,
) -> Vec<IniSection> {
    let mut sections = Vec::new();
    let mut current: Option<IniSection> = None;
    for (index, raw_line) in raw_lines.iter().enumerate() {
        let line_number = (index + 1) as u64;
        let line = without_comment(raw_line);
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            if let Some(section_name) = extract_section_header(raw_line) {
                if let Some(previous) = current.take() {
                    sections.push(previous);
                }
                current = Some(IniSection {
                    name: section_name.to_string(),
                    fields: Vec::new(),
                });
                continue;
            }
            issues.push(issue(
                ModHealthSeverity::Error,
                "section_malformed",
                "Section header is malformed",
                relative_file_path,
                None,
                Some(line_number),
            ));
        }
        let Some(section) = current.as_mut() else {
            continue;
        };
        if let Some((key, value)) = condition_directive(trimmed) {
            section.fields.push(IniField {
                key: key.to_string(),
                value: value.to_string(),
                line: line_number,
            });
            continue;
        }
        if let Some((key, value)) = assignment(trimmed) {
            section.fields.push(IniField {
                key: key.to_ascii_lowercase(),
                value: value.to_string(),
                line: line_number,
            });
            continue;
        }
        if let Some(value) = resource_reference_directive(trimmed) {
            section.fields.push(IniField {
                key: "ref".to_string(),
                value: value.to_string(),
                line: line_number,
            });
        }
    }
    if let Some(section) = current {
        sections.push(section);
    }
    sections
}

fn inspect_missing_local_commandlist_targets(
    sections: &[IniSection],
    relative_file_path: &str,
    issues: &mut Vec<ModHealthIssue>,
) {
    let declared_commandlists: std::collections::HashSet<String> = sections
        .iter()
        .map(|s| s.name.to_ascii_lowercase())
        .filter(|name| name.starts_with("commandlist"))
        .collect();
    for section in sections {
        for field in &section.fields {
            if !matches!(field.key.as_str(), "run" | "pre run" | "post run") {
                continue;
            }
            let target = field.value.trim();
            if target.contains(['\\', '/']) {
                continue;
            }
            let lower = target.to_ascii_lowercase();
            if lower.starts_with("commandlist") && !declared_commandlists.contains(&lower) {
                issues.push(issue(
                    ModHealthSeverity::Warning,
                    "missing_commandlist_target",
                    &format!("CommandList target '{target}' is not declared in this INI file"),
                    relative_file_path,
                    Some(&section.name),
                    Some(field.line),
                ));
            }
        }
    }
}

fn inspect_condition_structure(
    section: &IniSection,
    relative_file_path: &str,
    issues: &mut Vec<ModHealthIssue>,
) {
    let mut condition_stack: Vec<(u64, bool)> = Vec::new();
    for field in &section.fields {
        let directive = field.key.as_str();
        match directive {
            "if" => condition_stack.push((field.line, false)),
            "elif" => {
                if condition_stack.is_empty()
                    || condition_stack
                        .last()
                        .is_some_and(|(_, seen_else)| *seen_else)
                {
                    issues.push(issue(
                        ModHealthSeverity::Error,
                        "condition_order",
                        "elif must follow an open if before else",
                        relative_file_path,
                        Some(&section.name),
                        Some(field.line),
                    ));
                }
            }
            "else" => {
                let Some((_, seen_else)) = condition_stack.last_mut() else {
                    issues.push(issue(
                        ModHealthSeverity::Error,
                        "condition_order",
                        "else must follow an open if",
                        relative_file_path,
                        Some(&section.name),
                        Some(field.line),
                    ));
                    continue;
                };
                if *seen_else {
                    issues.push(issue(
                        ModHealthSeverity::Error,
                        "condition_order",
                        "if blocks may contain only one else",
                        relative_file_path,
                        Some(&section.name),
                        Some(field.line),
                    ));
                }
                *seen_else = true;
            }
            "endif" if condition_stack.pop().is_none() => issues.push(issue(
                ModHealthSeverity::Error,
                "condition_order",
                "endif has no matching if",
                relative_file_path,
                Some(&section.name),
                Some(field.line),
            )),
            _ => {}
        }
    }
    for (line, _) in condition_stack {
        issues.push(issue(
            ModHealthSeverity::Error,
            "condition_unbalanced",
            "if has no matching endif",
            relative_file_path,
            Some(&section.name),
            Some(line),
        ));
    }
}

fn collect_resource_file_references(
    section: &IniSection,
    relative_file_path: &str,
    inactive: bool,
    parsed: &mut ParsedIni,
) {
    for field in section
        .fields
        .iter()
        .filter(|field| field.key == "filename")
    {
        let resource_path = strip_quotes(&field.value).to_string();
        if resource_path.is_empty() {
            parsed.issues.push(issue(
                ModHealthSeverity::Warning,
                "resource_filename_empty",
                "Resource filename is empty",
                relative_file_path,
                Some(&section.name),
                Some(field.line),
            ));
            continue;
        }
        parsed.resource_files.push(ResourceFileReference {
            resource_path,
            source_file: relative_file_path.to_string(),
            section: section.name.clone(),
            line: field.line,
            inactive,
        });
    }
}

fn collect_resource_symbol_references(
    section: &IniSection,
    relative_file_path: &str,
    namespace: &str,
    inactive: bool,
    parsed: &mut ParsedIni,
) {
    for field in &section.fields {
        let source = format!("{} {}", field.key, field.value);
        for captures in RESOURCE_REFERENCE_RE.captures_iter(&source) {
            parsed.resource_symbols.push(ResourceSymbolReference {
                resource_name: normalize_resource_name(&captures[1]),
                namespace: namespace.to_string(),
                inactive,
                source_file: relative_file_path.to_string(),
                section: section.name.clone(),
                line: field.line,
            });
        }
    }
}

fn collect_controls(
    section: &IniSection,
    relative_file_path: &str,
    controls: &mut Vec<ModControl>,
) {
    let section_lower = section.name.to_ascii_lowercase();
    if section_lower == "present"
        && field_value(section, "run").is_some_and(|value| !value.trim().is_empty())
    {
        controls.push(ModControl {
            kind: ModControlKind::Present,
            section: section.name.clone(),
            file_path: relative_file_path.to_string(),
            key: None,
            back: None,
            variable: None,
            values: Vec::new(),
            default_value: None,
        });
        return;
    }
    if !section_lower.starts_with("key") || !section_has_cycle_type(section) {
        return;
    }

    let key = field_value(section, "key");
    let back = field_value(section, "back");
    let Some(variable_field) = section
        .fields
        .iter()
        .find(|field| field.key.starts_with('$') && !split_cycle_values(&field.value).is_empty())
    else {
        return;
    };
    let values = split_cycle_values(&variable_field.value);
    if values.len() < 2 {
        return;
    }
    let kind = if section_lower.contains("menu") {
        ModControlKind::MenuToggle
    } else {
        ModControlKind::KeyToggle
    };
    let default_value = field_value(section, "default")
        .filter(|value| values.iter().any(|candidate| candidate == value));
    let control = ModControl {
        kind,
        section: section.name.clone(),
        file_path: relative_file_path.to_string(),
        key,
        back,
        variable: Some(variable_field.key.clone()),
        values: values.clone(),
        default_value: default_value.clone(),
    };
    let shape_variable = control
        .variable
        .as_deref()
        .is_some_and(|variable| variable.to_ascii_lowercase().contains("shape"));
    controls.push(control);
    if shape_variable {
        controls.push(ModControl {
            kind: ModControlKind::ShapeVariable,
            section: section.name.clone(),
            file_path: relative_file_path.to_string(),
            key: None,
            back: None,
            variable: Some(variable_field.key.clone()),
            values,
            default_value,
        });
    }
}

fn section_has_cycle_type(section: &IniSection) -> bool {
    field_value(section, "type").is_some_and(|value| value.eq_ignore_ascii_case("cycle"))
}

fn field_value(section: &IniSection, key: &str) -> Option<String> {
    section
        .fields
        .iter()
        .find(|field| field.key == key)
        .map(|field| field.value.clone())
}

fn split_cycle_values(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .collect()
}
