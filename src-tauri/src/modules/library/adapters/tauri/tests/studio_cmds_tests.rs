use super::{
    save_studio_export_bytes_to_path, save_studio_export_bytes_to_path_with_limit,
    validate_blender_exe_path,
};
use crate::modules::library::adapters::tauri::glossy_skin_cmds::validate_reference_image_path;
use std::fs;
use tempfile::TempDir;

#[test]
fn validate_blender_exe_path_rejects_unc_relative_wrong_name_and_accepts_valid_blender() {
    assert!(validate_blender_exe_path("").is_err());
    assert!(validate_blender_exe_path("   ").is_err());
    assert!(validate_blender_exe_path(r"\\evil-host\share\blender.exe").is_err());
    assert!(validate_blender_exe_path("//evil-host/share/blender.exe").is_err());
    assert!(validate_blender_exe_path(r"\\?\UNC\evil-host\share\blender.exe").is_err());
    assert!(validate_blender_exe_path("blender.exe").is_err());
    assert!(validate_blender_exe_path(r"relative\dir\blender.exe").is_err());

    let dir = TempDir::new().unwrap();
    let wrong_exe = dir.path().join("cmd.exe");
    fs::write(&wrong_exe, b"MZ").unwrap();
    assert!(
        validate_blender_exe_path(&wrong_exe.to_string_lossy()).is_err(),
        "non-blender executable must be rejected"
    );

    let fake_script = dir.path().join("blender.exe.bat");
    fs::write(&fake_script, b"@echo hi").unwrap();
    assert!(
        validate_blender_exe_path(&fake_script.to_string_lossy()).is_err(),
        "disguised extension must be rejected"
    );

    let exe_name = if cfg!(windows) {
        "Blender.EXE"
    } else {
        "blender"
    };
    let valid_blender = dir.path().join(exe_name);
    fs::write(&valid_blender, b"MZ").unwrap();
    let canon = validate_blender_exe_path(&valid_blender.to_string_lossy())
        .expect("valid local blender executable must be accepted");
    assert_eq!(canon, fs::canonicalize(&valid_blender).unwrap());

    // Symlink check (runs where OS allows creating file symlinks; skipped cleanly if Windows lacks privilege)
    let link_path = dir.path().join("symlink_dir").join(exe_name);
    fs::create_dir_all(link_path.parent().unwrap()).unwrap();
    #[cfg(windows)]
    let link_res = std::os::windows::fs::symlink_file(&valid_blender, &link_path);
    #[cfg(unix)]
    let link_res = std::os::unix::fs::symlink(&valid_blender, &link_path);
    if link_res.is_ok() {
        assert!(
            validate_blender_exe_path(&link_path.to_string_lossy()).is_err(),
            "symlink to blender.exe must be rejected"
        );
    }
}

#[test]
fn validate_reference_image_path_rejects_unc_relative_dir_and_accepts_valid_local_file() {
    assert!(validate_reference_image_path("").is_err());
    assert!(validate_reference_image_path("  ").is_err());
    assert!(validate_reference_image_path(r"\\server\share\hair.png").is_err());
    assert!(validate_reference_image_path("//server/share/hair.png").is_err());
    assert!(validate_reference_image_path(r"\\?\UNC\server\share\hair.png").is_err());
    assert!(validate_reference_image_path("relative/hair.png").is_err());

    let dir = TempDir::new().unwrap();
    assert!(
        validate_reference_image_path(&dir.path().to_string_lossy()).is_err(),
        "directory path must be rejected"
    );

    let img_path = dir.path().join("ref.png");
    fs::write(&img_path, b"PNG").unwrap();
    let canon = validate_reference_image_path(&img_path.to_string_lossy())
        .expect("valid local image file must be accepted");
    assert_eq!(canon, fs::canonicalize(&img_path).unwrap());

    let link_path = dir.path().join("link_ref.png");
    #[cfg(windows)]
    let link_res = std::os::windows::fs::symlink_file(&img_path, &link_path);
    #[cfg(unix)]
    let link_res = std::os::unix::fs::symlink(&img_path, &link_path);
    if link_res.is_ok() {
        assert!(
            validate_reference_image_path(&link_path.to_string_lossy()).is_err(),
            "symlink reference image must be rejected"
        );
    }
}

#[test]
fn save_studio_export_bytes_validates_extension_magic_empty_and_size_limit() {
    let dir = TempDir::new().unwrap();

    // Valid GLB (12-byte header with "glTF" magic + minimal payload)
    let mut valid_glb = Vec::new();
    valid_glb.extend_from_slice(b"glTF");
    valid_glb.extend_from_slice(&2_u32.to_le_bytes());
    valid_glb.extend_from_slice(&16_u32.to_le_bytes());
    valid_glb.extend_from_slice(&[0_u8; 4]);
    let glb_path = dir.path().join("avatar.GLB");
    save_studio_export_bytes_to_path(&glb_path, &valid_glb).expect("valid GLB must save");
    assert_eq!(fs::read(&glb_path).unwrap(), valid_glb);

    // Valid WebM (EBML header [0x1A, 0x45, 0xDF, 0xA3] + payload)
    let valid_webm = vec![0x1A, 0x45, 0xDF, 0xA3, 0x9F, 0x42, 0x86, 0x81];
    let webm_path = dir.path().join("showcase.webm");
    save_studio_export_bytes_to_path(&webm_path, &valid_webm).expect("valid WebM must save");
    assert_eq!(fs::read(&webm_path).unwrap(), valid_webm);

    // Bad extension rejected
    assert!(save_studio_export_bytes_to_path(&dir.path().join("bad.exe"), &valid_glb).is_err());
    assert!(save_studio_export_bytes_to_path(&dir.path().join("bad.txt"), &valid_glb).is_err());
    assert!(save_studio_export_bytes_to_path(&dir.path().join("bad"), &valid_glb).is_err());

    // Empty bytes rejected
    assert!(save_studio_export_bytes_to_path(&dir.path().join("empty.glb"), &[]).is_err());
    assert!(save_studio_export_bytes_to_path(&dir.path().join("empty.webm"), &[]).is_err());

    // Bad magic rejected (and truncated GLB header)
    assert!(
        save_studio_export_bytes_to_path(&dir.path().join("bad_magic.glb"), b"NOPE1234567890")
            .is_err()
    );
    assert!(save_studio_export_bytes_to_path(&dir.path().join("short.glb"), b"glTF1234").is_err());
    assert!(save_studio_export_bytes_to_path(
        &dir.path().join("bad_magic.webm"),
        &[0x00, 0x01, 0x02, 0x03]
    )
    .is_err());

    // Size limit guard enforced without allocating >128 MiB
    assert!(
        save_studio_export_bytes_to_path_with_limit(
            &dir.path().join("too_big.glb"),
            &valid_glb,
            valid_glb.len() - 1
        )
        .is_err(),
        "payload above max_bytes must be rejected"
    );

    // Nonexistent parent directory rejected cleanly
    let missing_parent = dir.path().join("does_not_exist").join("avatar.glb");
    assert!(save_studio_export_bytes_to_path(&missing_parent, &valid_glb).is_err());

    // Relative / UNC paths rejected
    assert!(
        save_studio_export_bytes_to_path(std::path::Path::new("relative.glb"), &valid_glb).is_err()
    );
    assert!(save_studio_export_bytes_to_path(
        std::path::Path::new(r"\\server\share\avatar.glb"),
        &valid_glb
    )
    .is_err());
}
