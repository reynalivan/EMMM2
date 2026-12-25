use std::path::Path;

const BLOCKED_MOD_PAYLOAD_EXTENSIONS: &[&str] = &[
    "application",
    "appref-ms",
    "bat",
    "chm",
    "cmd",
    "com",
    "cpl",
    "dll",
    "exe",
    "hta",
    "img",
    "inf",
    "iso",
    "jar",
    "js",
    "jse",
    "lnk",
    "msc",
    "msi",
    "msix",
    "msixbundle",
    "msp",
    "mst",
    "pif",
    "ps1",
    "ps2",
    "psd1",
    "psm1",
    "py",
    "pyw",
    "reg",
    "scf",
    "scr",
    "url",
    "vbe",
    "vbs",
    "vhd",
    "vhdx",
    "wsf",
    "wsh",
];

const SAFE_OPEN_DOWNLOAD_EXTENSIONS: &[&str] = &[
    "7z", "bmp", "cfg", "gif", "gz", "ini", "jpeg", "jpg", "json", "md", "pdf", "png", "rar",
    "tar", "txt", "webp", "zip",
];

const IGNORABLE_MOD_HELPER_SCRIPT_EXTENSIONS: &[&str] = &["py", "pyw"];

pub fn blocked_mod_payload_extension(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?;
    BLOCKED_MOD_PAYLOAD_EXTENSIONS
        .iter()
        .copied()
        .find(|blocked| extension.eq_ignore_ascii_case(blocked))
}

/// Companion Python helper scripts (e.g. `genshin_merge_mods.py`, `Aiui_Face_Converter.py`)
/// are frequently bundled inside legitimate 3DMigoto mod archives. Archive extraction skips
/// writing these files to disk instead of aborting the whole import, while keeping standalone
/// downloads and Windows executables strictly blocked.
pub fn is_ignorable_mod_helper_script(path: &Path) -> bool {
    let Some(extension) = path.extension().and_then(|ext| ext.to_str()) else {
        return false;
    };
    IGNORABLE_MOD_HELPER_SCRIPT_EXTENSIONS
        .iter()
        .any(|allowed| extension.eq_ignore_ascii_case(allowed))
}

/// Returns true only for explicitly safe archive, image, or text document formats
/// suitable for `ShellExecuteW("open", ...)`.
pub fn is_safe_open_download_extension(path: &Path) -> bool {
    let Some(extension) = path.extension().and_then(|ext| ext.to_str()) else {
        return false;
    };
    SAFE_OPEN_DOWNLOAD_EXTENSIONS
        .iter()
        .any(|allowed| extension.eq_ignore_ascii_case(allowed))
}

#[cfg(test)]
mod tests {
    use super::{blocked_mod_payload_extension, is_safe_open_download_extension};
    use std::path::Path;

    #[test]
    fn detects_executable_and_script_extensions_case_insensitively() {
        for sample in [
            "mod-installer.EXE",
            "setup.ps1",
            "payload.url",
            "tweak.reg",
            "disk.iso",
            "patch.msp",
            "shortcut.pif",
        ] {
            assert!(
                blocked_mod_payload_extension(Path::new(sample)).is_some(),
                "expected {sample} to be blocked"
            );
        }
        assert_eq!(
            blocked_mod_payload_extension(Path::new("mod-pack.zip")),
            None
        );
    }

    #[test]
    fn safe_open_allowlist_permits_archives_and_media_only() {
        assert!(is_safe_open_download_extension(Path::new("mod.zip")));
        assert!(is_safe_open_download_extension(Path::new("preview.PNG")));
        assert!(!is_safe_open_download_extension(Path::new("payload.iso")));
        assert!(!is_safe_open_download_extension(Path::new("unknown.bin")));
        assert!(!is_safe_open_download_extension(Path::new("no_extension")));
    }
}
