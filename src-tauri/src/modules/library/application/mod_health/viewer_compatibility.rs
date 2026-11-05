use super::types::ModViewerCompatibilityPlan;
use crate::modules::library::application::ini::document::{
    list_ini_files, read_ini_document, IniDocument, IniReadMode,
};
use crate::modules::library::application::ini::write::save_ini_with_updates;
use crate::shared::errors::AppError;
use std::path::{Path, PathBuf};

struct IniSection<'a> {
    name: &'a str,
    header_line: usize,
    lines: Vec<&'a str>,
}

fn parse_sections(document: &IniDocument) -> Vec<IniSection<'_>> {
    let mut sections: Vec<IniSection<'_>> = Vec::new();
    for (line_index, line) in document.raw_lines.iter().enumerate() {
        let trimmed = line.trim();
        if let Some(name) = trimmed
            .strip_prefix('[')
            .and_then(|value| value.strip_suffix(']'))
        {
            sections.push(IniSection {
                name: name.trim(),
                header_line: line_index,
                lines: Vec::new(),
            });
        } else if let Some(section) = sections.last_mut() {
            section.lines.push(line);
        }
    }
    sections
}

fn property<'a>(lines: &'a [&str], key: &str) -> Option<&'a str> {
    lines.iter().find_map(|line| {
        let value = line.split([';', '#']).next()?.trim();
        let (name, value) = value.split_once('=')?;
        name.trim()
            .eq_ignore_ascii_case(key)
            .then_some(value.trim().trim_matches(['"', '\'']))
    })
}

fn section<'section, 'line>(
    sections: &'section [IniSection<'line>],
    name: &str,
) -> Option<&'section IniSection<'line>> {
    let mut matching = sections
        .iter()
        .filter(|candidate| candidate.name.eq_ignore_ascii_case(name));
    let first = matching.next()?;
    matching.next().is_none().then_some(first)
}

fn section_name_reference_exists(document: &IniDocument, name: &str) -> bool {
    document.raw_lines.iter().any(|line| {
        let value = line.split([';', '#']).next().unwrap_or_default().trim();
        value.split_once('=').is_some_and(|(key, target)| {
            key.trim().eq_ignore_ascii_case("run") && target.trim().eq_ignore_ascii_case(name)
        })
    })
}

fn is_role_suffix(base: &str) -> bool {
    ["position", "blend", "texcoord"]
        .iter()
        .any(|suffix| base.to_ascii_lowercase().ends_with(suffix))
}

fn resource_file_exists_inside_root(root: &Path, ini_path: &Path, filename: &str) -> bool {
    let normalized = filename.replace(['\\', '/'], std::path::MAIN_SEPARATOR_STR);
    let candidate = PathBuf::from(normalized);
    let path = if candidate.is_absolute() {
        candidate
    } else {
        ini_path.parent().unwrap_or(root).join(candidate)
    };
    path.canonicalize()
        .is_ok_and(|resolved| resolved.starts_with(root) && resolved.is_file())
}

fn has_buffer_resource(
    sections: &[IniSection<'_>],
    name: &str,
    root: &Path,
    ini_path: &Path,
) -> bool {
    section(sections, name).is_some_and(|resource| {
        property(&resource.lines, "type").is_some_and(|kind| kind.eq_ignore_ascii_case("buffer"))
            && property(&resource.lines, "filename")
                .is_some_and(|filename| resource_file_exists_inside_root(root, ini_path, filename))
    })
}

fn candidate_plan(
    root: &Path,
    document: &IniDocument,
    relative_ini_path: String,
    active_documents: &[IniDocument],
) -> Option<ModViewerCompatibilityPlan> {
    if document.mode != IniReadMode::Structured {
        return None;
    }
    let sections = parse_sections(document);
    let mut candidates = Vec::new();

    for position in sections.iter().filter(|item| {
        item.name
            .get(.."TextureOverride".len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("TextureOverride"))
    }) {
        let base = position.name.get("TextureOverride".len()..)?;
        if base.is_empty() || is_role_suffix(base) {
            continue;
        }
        let resource_name = format!("Resource{base}");
        if !property(&position.lines, "vb0")
            .is_some_and(|value| value.eq_ignore_ascii_case(&resource_name))
            || !has_buffer_resource(&sections, &resource_name, root, &document.file_path)
        {
            continue;
        }

        let next_name = format!("TextureOverride{base}Position");
        if sections
            .iter()
            .any(|item| item.name.eq_ignore_ascii_case(&next_name))
            || active_documents
                .iter()
                .any(|other| section_name_reference_exists(other, position.name))
        {
            continue;
        }

        let mut has_index_component = false;
        for draw in sections.iter().filter(|item| {
            item.name
                .get(..("TextureOverride".len() + base.len()))
                .is_some_and(|prefix| {
                    prefix[.."TextureOverride".len()].eq_ignore_ascii_case("TextureOverride")
                        && prefix["TextureOverride".len()..].eq_ignore_ascii_case(base)
                })
        }) {
            let Some(suffix) = draw.name.get(("TextureOverride".len() + base.len())..) else {
                continue;
            };
            if suffix.is_empty() || property(&draw.lines, "match_first_index").is_none() {
                continue;
            }
            let Some(ib) = property(&draw.lines, "ib") else {
                continue;
            };
            let expected_ib = format!("Resource{base}{suffix}IB");
            if ib.eq_ignore_ascii_case(&expected_ib)
                && has_buffer_resource(&sections, &expected_ib, root, &document.file_path)
            {
                has_index_component = true;
                break;
            }
        }
        if has_index_component {
            candidates.push(ModViewerCompatibilityPlan {
                relative_ini_path: relative_ini_path.clone(),
                source_hash: document.source_hash.clone(),
                section_name: position.name.to_string(),
                prepared_section_name: next_name,
            });
        }
    }

    (candidates.len() == 1).then(|| candidates.remove(0))
}

fn read_active_documents(root: &Path) -> Result<Vec<(String, IniDocument)>, AppError> {
    let mut documents = Vec::new();
    for path in list_ini_files(root)? {
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        if file_name.to_ascii_lowercase().starts_with("disabled") {
            continue;
        }
        let relative_path = path
            .strip_prefix(root)
            .map_err(|_| AppError::Security("INI escaped mod folder".to_string()))?
            .to_string_lossy()
            .replace('\\', "/");
        documents.push((relative_path, read_ini_document(&path)?));
    }
    Ok(documents)
}

pub fn inspect_mod_viewer_compatibility(
    mod_root: &Path,
) -> Result<Option<ModViewerCompatibilityPlan>, AppError> {
    let root = mod_root.canonicalize()?;
    let documents = read_active_documents(&root)?;
    let active_documents = documents
        .iter()
        .map(|(_, document)| document.clone())
        .collect::<Vec<_>>();
    let plans = documents
        .into_iter()
        .filter_map(|(relative_path, document)| {
            candidate_plan(&root, &document, relative_path, &active_documents)
        })
        .collect::<Vec<_>>();
    Ok((plans.len() == 1)
        .then(|| plans.into_iter().next())
        .flatten())
}

pub fn apply_mod_viewer_compatibility(
    mod_root: &Path,
    expected_plan: &ModViewerCompatibilityPlan,
) -> Result<(), AppError> {
    let root = mod_root.canonicalize()?;
    let current_plan = inspect_mod_viewer_compatibility(&root)?;
    if current_plan.as_ref() != Some(expected_plan) {
        return Err(AppError::Validation(
            "The mod INI changed after the compatibility prompt; reopen the viewer to review the current file".to_string(),
        ));
    }

    let ini_path = root.join(&expected_plan.relative_ini_path);
    let document = read_ini_document(&ini_path)?;
    let sections = parse_sections(&document);
    let position = section(&sections, &expected_plan.section_name).ok_or_else(|| {
        AppError::Validation("The target INI section no longer exists".to_string())
    })?;
    let current_header = &document.raw_lines[position.header_line];
    let open = current_header.find('[').ok_or_else(|| {
        AppError::Validation("The target INI section header is malformed".to_string())
    })?;
    let close = current_header.rfind(']').ok_or_else(|| {
        AppError::Validation("The target INI section header is malformed".to_string())
    })?;
    let replacement = format!(
        "{}[{}]{}",
        &current_header[..open],
        expected_plan.prepared_section_name,
        &current_header[close + 1..]
    );
    save_ini_with_updates(
        &document,
        &expected_plan.source_hash,
        &[(position.header_line, replacement)],
    )
}

#[cfg(test)]
mod tests {
    use super::{apply_mod_viewer_compatibility, inspect_mod_viewer_compatibility};
    use std::fs;

    fn write_viewer_mod(folder: &Path) -> String {
        fs::create_dir_all(folder).unwrap();
        let ini = "[TextureOverrideaiuiob4]\n\
hash = 76378a88\n\
vb0 = Resourceaiuiob4\n\
\n\
[TextureOverrideaiuiob4IB]\n\
hash = 9c9dc45b\n\
handling = skip\n\
drawindexed = auto\n\
\n\
[TextureOverrideaiuiob4A]\n\
hash = 9c9dc45b\n\
match_first_index = 0\n\
ib = Resourceaiuiob4AIB\n\
\n\
[Resourceaiuiob4]\n\
type = Buffer\n\
stride = 24\n\
filename = aiuiob4.buf\n\
\n\
[Resourceaiuiob4AIB]\n\
type = Buffer\n\
format = DXGI_FORMAT_R32_UINT\n\
filename = aiuiob4A.ib\n";
        fs::write(folder.join("aiuiob4.ini"), ini).unwrap();
        fs::write(folder.join("aiuiob4.buf"), [0_u8; 24]).unwrap();
        fs::write(folder.join("aiuiob4A.ib"), [0_u8; 4]).unwrap();
        ini.to_string()
    }

    use std::path::Path;

    #[test]
    fn detects_only_a_generic_position_section_with_matching_mesh_buffers() {
        let folder = tempfile::tempdir().unwrap();
        write_viewer_mod(&folder.path().join("Mod"));
        let plan = inspect_mod_viewer_compatibility(&folder.path().join("Mod"))
            .unwrap()
            .unwrap();

        assert_eq!(plan.relative_ini_path, "aiuiob4.ini");
        assert_eq!(plan.section_name, "TextureOverrideaiuiob4");
        assert_eq!(plan.prepared_section_name, "TextureOverrideaiuiob4Position");
    }

    #[test]
    fn applies_compatibility_with_original_backup_and_preserved_bytes() {
        let folder = tempfile::tempdir().unwrap();
        let mod_root = folder.path().join("Mod");
        let original = write_viewer_mod(&mod_root);
        let plan = inspect_mod_viewer_compatibility(&mod_root)
            .unwrap()
            .unwrap();

        apply_mod_viewer_compatibility(&mod_root, &plan).unwrap();

        let updated = fs::read_to_string(mod_root.join("aiuiob4.ini")).unwrap();
        assert!(updated.contains("[TextureOverrideaiuiob4Position]"));
        assert_eq!(
            fs::read_to_string(mod_root.join("aiuiob4.ini.bak")).unwrap(),
            original
        );
    }

    #[test]
    fn preserves_an_existing_bak_before_preparing_compatibility() {
        let folder = tempfile::tempdir().unwrap();
        let mod_root = folder.path().join("Mod");
        let original = write_viewer_mod(&mod_root);
        let previous_backup = b"backup from an earlier edit";
        fs::write(mod_root.join("aiuiob4.ini.bak"), previous_backup).unwrap();
        let plan = inspect_mod_viewer_compatibility(&mod_root)
            .unwrap()
            .unwrap();

        apply_mod_viewer_compatibility(&mod_root, &plan).unwrap();

        assert_eq!(
            fs::read(mod_root.join("aiuiob4.ini.bak.1")).unwrap(),
            previous_backup
        );
        assert_eq!(
            fs::read(mod_root.join("aiuiob4.ini.bak")).unwrap(),
            original.as_bytes()
        );
        assert!(fs::read_to_string(mod_root.join("aiuiob4.ini"))
            .unwrap()
            .contains("[TextureOverrideaiuiob4Position]"));
    }

    #[test]
    fn refuses_to_apply_a_stale_plan() {
        let folder = tempfile::tempdir().unwrap();
        let mod_root = folder.path().join("Mod");
        write_viewer_mod(&mod_root);
        let plan = inspect_mod_viewer_compatibility(&mod_root)
            .unwrap()
            .unwrap();
        fs::write(mod_root.join("aiuiob4.ini"), "[updated]\n").unwrap();

        assert!(apply_mod_viewer_compatibility(&mod_root, &plan).is_err());
        assert!(!mod_root.join("aiuiob4.ini.bak").exists());
    }
}
