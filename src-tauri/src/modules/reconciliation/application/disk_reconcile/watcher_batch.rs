use std::collections::BTreeSet;
use std::path::Path;

use crate::modules::workspace::application::scanner::watcher::ModWatchEvent;

#[derive(Debug, Clone, Default)]
pub struct WatcherRenameHints {
    pub object_renames: Vec<(String, String)>,
    pub mod_renames: Vec<(String, String)>,
    pub explicit_object_renames: BTreeSet<(String, String)>,
    pub explicit_mod_renames: BTreeSet<(String, String)>,
}

fn relative_path(path: &str, mods_path: &Path) -> Option<String> {
    if let Ok(relative) = Path::new(path).strip_prefix(mods_path) {
        return Some(relative.to_string_lossy().into_owned());
    }
    let path = crate::shared::path_key::physical_namespace_path(Path::new(path)).ok()?;
    let mods_path = crate::shared::path_key::physical_namespace_path(mods_path).ok()?;
    let relative = path.strip_prefix(&mods_path).ok()?;
    Some(relative.to_string_lossy().into_owned())
}

fn component_count(path: &str) -> usize {
    Path::new(path).components().count()
}

pub fn collect_changed_paths(events: &[ModWatchEvent]) -> Vec<String> {
    let mut changed_paths = Vec::new();

    for event in events {
        match event {
            ModWatchEvent::Created(path)
            | ModWatchEvent::Removed(path)
            | ModWatchEvent::Modified(path) => {
                changed_paths.push(path.clone());
            }
            ModWatchEvent::Renamed { from, to } => {
                changed_paths.push(from.clone());
                changed_paths.push(to.clone());
            }
            ModWatchEvent::RenameResolution { from, to, .. } => {
                changed_paths.extend(from.iter().cloned());
                changed_paths.extend(to.iter().cloned());
            }
            ModWatchEvent::Error(_) => {}
        }
    }

    changed_paths
}

pub fn collect_rename_hints(mods_path: &Path, events: &[ModWatchEvent]) -> WatcherRenameHints {
    let mut object_renames = BTreeSet::new();
    let mut mod_renames = BTreeSet::new();
    let mut explicit_object_renames = BTreeSet::new();
    let mut explicit_mod_renames = BTreeSet::new();

    for event in events {
        let (from, to, is_explicit) = match event {
            ModWatchEvent::Renamed { from, to } => (from, to, false),
            ModWatchEvent::RenameResolution {
                from: Some(from),
                to: Some(to),
                apply_as_rename: true,
                ..
            } => (from, to, true),
            ModWatchEvent::Created(_)
            | ModWatchEvent::Removed(_)
            | ModWatchEvent::Modified(_)
            | ModWatchEvent::RenameResolution { .. }
            | ModWatchEvent::Error(_) => continue,
        };

        let Some(relative_from) = relative_path(from, mods_path) else {
            continue;
        };
        let Some(relative_to) = relative_path(to, mods_path) else {
            continue;
        };

        let from_depth = component_count(&relative_from);
        let to_depth = component_count(&relative_to);

        if from_depth == 1 && to_depth == 1 {
            if is_explicit {
                explicit_object_renames.insert((relative_from.clone(), relative_to.clone()));
            }
            object_renames.insert((relative_from, relative_to));
            continue;
        }

        if from_depth >= 2 && to_depth >= 2 {
            if is_explicit {
                explicit_mod_renames.insert((relative_from.clone(), relative_to.clone()));
            }
            mod_renames.insert((relative_from, relative_to));
        }
    }

    WatcherRenameHints {
        object_renames: object_renames.into_iter().collect(),
        mod_renames: mod_renames.into_iter().collect(),
        explicit_object_renames,
        explicit_mod_renames,
    }
}

#[cfg(test)]
mod tests {
    use super::{collect_changed_paths, collect_rename_hints};
    use crate::modules::workspace::application::scanner::watcher::ModWatchEvent;
    use std::path::Path;

    #[cfg(windows)]
    #[test]
    fn canonical_rename_events_keep_exact_relative_names() {
        let hints = collect_rename_hints(
            Path::new(r"C:\Mods"),
            &[ModWatchEvent::Renamed {
                from: r"\\?\C:\Mods\Alice. \Blue".to_string(),
                to: r"\\?\C:\Mods\Alice. \DISABLED Blue".to_string(),
            }],
        );
        assert_eq!(
            hints.mod_renames,
            vec![(
                r"Alice. \Blue".to_string(),
                r"Alice. \DISABLED Blue".to_string()
            )]
        );
        assert!(collect_rename_hints(
            Path::new(r"C:\Mods"),
            &[ModWatchEvent::Renamed {
                from: r"\\?\C:\ModsOther\Alice\Blue".to_string(),
                to: r"\\?\C:\ModsOther\Alice\DISABLED Blue".to_string()
            }]
        )
        .mod_renames
        .is_empty());
    }

    #[test]
    fn collect_changed_paths_keeps_both_rename_sides() {
        let paths = collect_changed_paths(&[
            ModWatchEvent::Created("E:/Mods/Alice/New".to_string()),
            ModWatchEvent::Renamed {
                from: "E:/Mods/Alice/Old".to_string(),
                to: "E:/Mods/Alice/New".to_string(),
            },
        ]);

        assert_eq!(paths.len(), 3);
        assert!(paths.iter().any(|value| value.ends_with("Alice/New")));
        assert!(paths.iter().any(|value| value.ends_with("Alice/Old")));
    }

    #[test]
    fn collect_rename_hints_splits_object_and_mod_renames() {
        let expected_mod_from = "Alice/Old Mod".to_string();
        let expected_mod_to = "Alice/New Mod".to_string();
        let hints = collect_rename_hints(
            Path::new("E:/Mods"),
            &[
                ModWatchEvent::Renamed {
                    from: "E:/Mods/Alice".to_string(),
                    to: "E:/Mods/DISABLED Alice".to_string(),
                },
                ModWatchEvent::Renamed {
                    from: "E:/Mods/Alice/Old Mod".to_string(),
                    to: "E:/Mods/Alice/New Mod".to_string(),
                },
            ],
        );

        assert_eq!(
            hints.object_renames,
            vec![("Alice".to_string(), "DISABLED Alice".to_string())]
        );
        assert_eq!(
            hints.mod_renames,
            vec![(expected_mod_from, expected_mod_to)]
        );
    }

    #[test]
    fn collect_rename_hints_includes_prefix_toggle_renames() {
        let expected_from = "Alice/Blue".to_string();
        let expected_to = "Alice/DISABLED Blue".to_string();

        let hints = collect_rename_hints(
            Path::new("E:/Mods"),
            &[ModWatchEvent::Renamed {
                from: "E:/Mods/Alice/Blue".to_string(),
                to: "E:/Mods/Alice/DISABLED Blue".to_string(),
            }],
        );

        assert_eq!(hints.mod_renames, vec![(expected_from, expected_to)]);
    }
}
