//! Spec-driven 3DMigoto / XXMI section and directive classification table.
//!
//! Adapted from the `IniHandler.cpp` taxonomy used by `XXMI-Menu-Maker`.

use regex::Regex;
use std::sync::LazyLock;

/// Section prefixes participating in namespace scoping (order matches `IniHandler.cpp`).
pub const NAMESPACED_SECTION_PREFIXES: &[&str] = &[
    "ShaderOverride",
    "ShaderRegex",
    "TextureOverride",
    "CustomShader",
    "CommandList",
    "BuiltInCustomShader",
    "BuiltInCommandList",
    "Resource",
    "Key",
    "Preset",
    "Include",
    "Pool",
];

/// Global sections that are never namespaced and may repeat (appended on merge).
pub const GLOBAL_SECTIONS: &[&str] = &[
    "Present",
    "Constants",
    "ClearRenderTargetView",
    "ClearDepthStencilView",
    "ClearUnorderedAccessViewUint",
    "ClearUnorderedAccessViewFloat",
    "Loader",
    "Logging",
    "System",
    "Device",
    "Stereo",
    "Rendering",
    "Hunting",
    "Profile",
    "ConvergenceMap",
];

pub const PATH_DIRECTIVES: &[&str] = &[
    "filename",
    "vs",
    "ps",
    "gs",
    "hs",
    "ds",
    "cs",
    "include",
    "include_recursive",
    "exclude_recursive",
    "override_directory",
    "cache_directory",
    "storage_directory",
];

pub const REFERENCE_DIRECTIVES: &[&str] = &["run", "ref", "this", "checktextureoverride"];

pub const FLOW_KEYWORDS: &[&str] = &["if", "elif", "else", "endif", "while", "endwhile"];

pub const SCALAR_DIRECTIVES: &[&str] = &[
    "type",
    "hash",
    "stride",
    "format",
    "handling",
    "blend",
    "cull",
    "clear",
    "alpha",
    "topology",
    "array",
    "data",
    "depth_enable",
    "stencil_enable",
    "depth_clip_enable",
    "depth_write_mask",
    "depth_func",
    "front",
    "filter_index",
    "match_first_index",
    "match_priority",
    "match_type",
    "match_format",
    "match_width",
    "match_height",
    "match_mips",
    "override_vertex_count",
    "override_byte_stride",
    "uav_byte_stride",
    "vb0",
    "vb1",
    "vb2",
    "ib",
    "draw",
    "drawindexed",
    "dispatch",
    "drawindexedinstanced",
    "shader_model",
    "bind_flags",
    "pool_size",
    "pool_index_type",
    "pool_variable_default_value",
    "store",
    "width",
    "height",
    "mips",
    "msaa",
    "msaa_quality",
    "alpha_to_coverage",
    "sample_mask",
    "target",
    "launch",
    "module",
    "require_admin",
    "key",
    "back",
    "wrap",
    "smart",
    "transition",
    "transition_type",
    "delay",
    "release_delay",
    "condition",
    "allow_duplicate_hash",
    "loader",
    "hunting",
    "marking_mode",
    "next_marking_mode",
    "marking_actions",
    "namespace",
    "temps",
    "flags",
    "mode",
    "blend_factor",
    "post",
    "pre",
    "local",
    "global",
    "persist",
    "user_config",
    "pool_element_type_switch_reset",
    "allow_check_interface",
    "allow_create_device",
    "allow_platform_update",
    "skip_early_includes_load",
    "config_initialization_delay",
    "settings_auto_save_interval",
    "dll_initialization_delay",
    "screen_width",
    "screen_height",
    "upscaling",
    "full_screen",
    "force_stereo",
    "get_resolution_from",
    "hide_cursor",
    "automatic_mode",
    "unlock_separation",
    "unlock_convergence",
    "create_profile",
    "force_no_nvapi",
    "shader_hash",
    "texture_hash",
    "rasterizer_disable_scissor",
    "stereo_params",
    "ini_params",
    "cache_shaders",
    "debug",
    "calls",
    "show_warnings",
    "crash",
    "debug_locks",
    "convergence",
    "separation",
    "force_cpu_affinity",
    "unbuffered",
    "input",
    "log_level",
    "allow_buffer_resize",
    "track_region_hashes",
    "track_texture_updates",
    "fix_sv_position",
    "dump_usage",
    "export_hlsl",
    "export_shaders",
    "export_fixed",
    "recursive_include",
    "repeat_rate",
    "verbose_overlay",
    "analyse_frame",
    "analyse_options",
    "reload_fixes",
    "toggle_hunting",
    "reload_config",
    "wipe_user_config",
    "show_original",
    "monitor_performance",
    "done_hunting",
    "take_screenshot",
];

static VARIABLE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\$[A-Za-z0-9_]+$").expect("valid var regex"));
static INI_PARAM_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[xyzw]\d*$").expect("valid ini param regex"));
static SHADER_SLOT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:(?:[a-z]{2,4}-)?(?:[tu]|cb)\d+|o[0-9dD]|u\d|g\d|t\d|s\d)$")
        .expect("valid shader slot regex")
});
static INDEXED_LHS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([A-Za-z_$][A-Za-z0-9_]*)\s*(\[[^\]]*\])$").expect("valid indexed lhs regex")
});

/// Returns the matching namespaced section prefix if `section_name` belongs to one.
pub fn section_prefix_of(section_name: &str) -> Option<&'static str> {
    let trimmed = section_name.trim();
    NAMESPACED_SECTION_PREFIXES.iter().copied().find(|prefix| {
        trimmed.len() >= prefix.len()
            && trimmed[..prefix.len()].eq_ignore_ascii_case(prefix)
            && (trimmed.len() == prefix.len() || !trimmed[prefix.len()..].starts_with(' '))
    })
}

pub fn is_global_section(section_name: &str) -> bool {
    let trimmed = section_name.trim();
    GLOBAL_SECTIONS
        .iter()
        .any(|g| trimmed.eq_ignore_ascii_case(g))
}

pub fn is_path_directive(lhs: &str) -> bool {
    let key = lhs.trim();
    PATH_DIRECTIVES.iter().any(|d| key.eq_ignore_ascii_case(d))
}

pub fn is_reference_directive(lhs: &str) -> bool {
    let key = lhs.trim();
    REFERENCE_DIRECTIVES
        .iter()
        .any(|d| key.eq_ignore_ascii_case(d))
}

pub fn is_scalar_directive(lhs: &str) -> bool {
    let key = lhs.trim();
    SCALAR_DIRECTIVES
        .iter()
        .any(|d| key.eq_ignore_ascii_case(d))
}

pub fn is_flow_keyword(token: &str) -> bool {
    let key = token.trim();
    FLOW_KEYWORDS.iter().any(|k| key.eq_ignore_ascii_case(k))
}

pub fn is_variable_token(token: &str) -> bool {
    VARIABLE_RE.is_match(token.trim())
}

pub fn is_ini_param_token(token: &str) -> bool {
    INI_PARAM_RE.is_match(token.trim())
}

pub fn is_shader_slot_token(token: &str) -> bool {
    SHADER_SLOT_RE.is_match(token.trim())
}

pub fn strip_index_suffix(lhs: &str) -> &str {
    let trimmed = lhs.trim();
    INDEXED_LHS_RE
        .captures(trimmed)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str())
        .unwrap_or(trimmed)
}

pub fn is_namespaced_lhs_candidate(lhs: &str) -> bool {
    let base = strip_index_suffix(lhs);
    if base.contains('\\') {
        return true;
    }
    section_prefix_of(base).is_some()
}
