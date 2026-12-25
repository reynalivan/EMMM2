//! Self-contained 3DMigoto textured-quad HLSL shader for KeyViewer Card Image mode.
//!
//! Adapted from SinsOfSeven's `draw_2d.hlsl` / `UIElement.hlsl` pattern used in MenuCreator.
//! Uses `IniParams[94]` (saved & restored in `KeyViewer.ini` around every draw) so it does not
//! collide with mods that use `NuraThings` (`IniParams[87]`).

use std::path::{Path, PathBuf};

use crate::shared::errors::AppError;

use super::atomic::atomic_write;

pub const KEYVIEWER_CARD_SHADER_REL_PATH: &str = "shaders/EMMMKeyViewerCard.hlsl";

pub const KEYVIEWER_CARD_HLSL: &str = r#"// EMMM KeyViewer Card Image Quad Shader (DX11 / 3DMigoto)
// Adapted from SinsOfSeven's draw_2d.hlsl / UIElement.hlsl community 3DMigoto pattern.
// Uses IniParams[94..95] (backed up and restored per draw only when a panel is active)
// to stay isolated from mods relying on NuraThings (IniParams[87]).
//   IniParams[94] = (raw_ndc_w, card_ratio_h_over_w, offset_x, offset_y)
//   IniParams[95] = (anchor_code, screen_aspect_w_over_h, card_width_px, card_height_px)
//     anchor_code: 0=BottomLeft, 1=TopLeft, 2=TopRight, 3=BottomRight

Texture1D<float4> IniParams : register(t120);

#define EMMM_CARD_SPEC IniParams[94]
#define EMMM_CARD_META IniParams[95]

struct vs2ps {
    float4 pos : SV_Position0;
    float2 uv  : TEXCOORD1;
};

#ifdef VERTEX_SHADER
void main(out vs2ps output, uint vertex : SV_VertexID)
{
    float cw = EMMM_CARD_SPEC.x;
    float card_ratio = EMMM_CARD_SPEC.y;
    float off_x = EMMM_CARD_SPEC.z;
    float off_y = EMMM_CARD_SPEC.w;
    float anchor = EMMM_CARD_META.x;
    float asp = max(EMMM_CARD_META.y, 0.25);

    float ch = cw * asp * card_ratio;
    if (ch > 1.72) {
        float s = 1.72 / ch;
        cw *= s;
        ch = 1.72;
    }

    float l = (anchor >= 1.5) ? (0.96 - cw + off_x) : (-0.96 + off_x);
    float b = (anchor >= 0.5 && anchor <= 2.5) ? (0.92 - ch + off_y) : (-0.92 + off_y);
    l = clamp(l, -0.98, 0.98 - cw);
    b = clamp(b, -0.98, 0.98 - ch);
    float r = l + cw;
    float t = b + ch;

    switch (vertex) {
        case 0:
            output.pos = float4(l, t, 0, 1);
            output.uv  = float2(0, 0);
            break;
        case 1:
            output.pos = float4(r, t, 0, 1);
            output.uv  = float2(1, 0);
            break;
        case 2:
            output.pos = float4(l, b, 0, 1);
            output.uv  = float2(0, 1);
            break;
        default:
            output.pos = float4(r, b, 0, 1);
            output.uv  = float2(1, 1);
            break;
    }
}
#endif

#ifdef PIXEL_SHADER
Texture2D<float4> card_tex : register(t100);

void main(vs2ps input, out float4 result : SV_Target0)
{
    float2 tex_size = EMMM_CARD_META.zw;
    if (tex_size.x < 1 || tex_size.y < 1) discard;

    // Manual bilinear Load() stays independent of dirty game sampler state s0.
    // Early-discard fully transparent rounded corners to avoid unnecessary blending.
    float2 px = input.uv * tex_size - 0.5;
    int2 base = int2(floor(px));
    float2 frac_xy = frac(px);
    int2 max_c = int2(int(tex_size.x) - 1, int(tex_size.y) - 1);

    int2 c0 = clamp(base, int2(0, 0), max_c);
    int2 c1 = clamp(base + int2(1, 0), int2(0, 0), max_c);
    int2 c2 = clamp(base + int2(0, 1), int2(0, 0), max_c);
    int2 c3 = clamp(base + int2(1, 1), int2(0, 0), max_c);

    float4 tl = card_tex.Load(int3(c0, 0));
    float4 tr = card_tex.Load(int3(c1, 0));
    float4 bl = card_tex.Load(int3(c2, 0));
    float4 br = card_tex.Load(int3(c3, 0));

    if (tl.a + tr.a + bl.a + br.a <= 0.001) discard;

    float4 top_row = lerp(tl, tr, frac_xy.x);
    float4 bot_row = lerp(bl, br, frac_xy.x);
    result = lerp(top_row, bot_row, frac_xy.y);
}
#endif
"#;

pub fn write_card_shader(generation_root: &Path) -> Result<PathBuf, AppError> {
    let target = generation_root.join(KEYVIEWER_CARD_SHADER_REL_PATH);
    atomic_write(&target, KEYVIEWER_CARD_HLSL)?;
    Ok(target)
}

pub fn keybind_card_file_name(index: usize, page_index: usize) -> String {
    if page_index == 0 {
        format!("character_{index:03}.dds")
    } else {
        format!("character_{index:03}_p{page_index}.dds")
    }
}
