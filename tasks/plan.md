# Implementation Plan: HairDeck High-Impact Adoptions for EMMM2

## Overview

Adopt all five high-impact pure-math and engineering capabilities inspired by `hyz317/HairDeck` directly into EMMM2's native Rust + React 19 / Three.js WebGPU stack (Studio Brain V5 baseline) **without** introducing Python, PyTorch, CUDA, Blender, or third-party AI model weights:

1. **Canonical Face-Width Head Frame (`W`) & Calibrated Matte Skull Proxy** (P1) — eliminates Chibi ↔ Tall constant drift in 3D face nesting / topology checks and gives `HairOnly`/headless mods an instant offline reference skull.
2. **Verlet Hair & Ribbon Spring Physics + Head Sphere Collider** (P1) — replaces rigid single-block hair motion with live multi-chain Verlet sway, dual-segment `skin_blend` anti-tearing, rigid leading-run anti-pop, and a `Head Turn` physics test mode.
3. **Weiszfeld OKLab Geometric-Median Palette Extractor & Per-Lock Strand Depth** (P2) — hardens reference-image hair palette extraction against background/specular outliers and adds subtle per-UV-island micro-lightness separation.
4. **Native `.glb` Exporter & 3s Showcase `.webm` Recorder** (P2) — exports edited 3D models (Body Shape + Recolor + Ombre + Stocking) via lazy-loaded `GLTFExporter` with binary chunk validation, and records clean 360° Turntable / Head-Turn `.webm` clips via `MediaRecorder` + typed Tauri atomic save command.
5. **Preflight 3DMigoto Buffer Sanity Gate & Portrait Auto-Crop Cover Mode** (P3) — validates mutated `Position.buf`/`Blend.buf` before `write_atomic` and adds Head/Portrait auto-framing to both `LiveMod3dViewport` and `BatchCoverGeneratorModal`.

## Architecture Decisions

- **Zero Python / Zero Blender / Zero New npm Crates:** All physics, framing, color math, and validation run natively in pure TypeScript / Rust. `.glb` export uses `three/examples/jsm/exporters/GLTFExporter.js` via dynamic `import()` so the main Vite bundle stays well within `pnpm check:bundle` limits; `.webm` recording uses WebView2's native `canvas.captureStream(30)` + `MediaRecorder`.
- **Strict Tauri v2 Bridge Hygiene:** Saving `.glb` / `.webm` uses `@tauri-apps/plugin-dialog` `save()` paired with a single new typed Specta command `save_studio_export_bytes_cmd` (strict extension allowlist `.glb` / `.webm`, bounded payload size cap, atomic write), registered in `src-tauri/src/lib.rs` and whitelisted in `src-tauri/permissions/app-commands.toml`.
- **Backwards-Compatible Schema Evolution:** `RecolorParams.strand_depth: u8` uses `#[serde(default)]` (default `0`), keeping all existing saved presets, undo snapshots, and Studio recipes 100% compatible.
- **Canonical Head Unit (`W`):** Following HairDeck's empirical finding across 36,440 anime avatars, head-local probes and skull collider radii scale by face width `W` (derived from `cavityWidthX` → `neckRing3D.radius * 3.1` → `0.132 * anatHeight`), anchoring at face-top `O` with skull ellipsoid radii `(0.405W, 0.50W, 0.50W)` centered at `faceCenter + (0, +0.10W, -0.20W)`.
- **No Mutation of Real XXMI Game Fixtures:** All real-mod validation remains strictly read-only under `real_mods_audit_tests.rs`.

## Dependency Graph & Parallelization

```
Phase 1: Head Frame (W) + Matte Skull Proxy [Tasks 1-2] (Foundation)
    │
    ├──► Phase 2: Hair Verlet Physics + Head Collider [Tasks 3-4] (FE 3D Engine)
    │
    ├──► Phase 3: OKLab Weiszfeld Palette + Strand Depth [Tasks 5-6] (Rust Recolor + UI)
    │
    └──► Phase 4 & 5: GLB/WebM Export + Buffer Gate + Portrait Cover [Tasks 7-10]
             (Task 7 Rust save cmd → Task 8 recorder; Task 9 Rust gate & Task 10 Portrait independent)
```

Once **Phase 1** lands, **Phase 2**, **Phase 3**, and **Task 9** touch disjoint files and can execute in parallel.

## Task List

### Phase 1 (P1): Canonical Face-Width Head Frame (`W`) & Matte Skull Proxy

- [ ] **Task 1 (`S`, 4 files):** Extract `headFrame.ts` (face-width `W` estimation, face-top anchor `O`, calibrated skull ellipsoid parameters) and parameterize fixed centimeter constants in `faceNestingBvh.ts` and Rust `mesh_topology.rs` relative to `W` (preserving fallback clamps for extreme rigs).
- [ ] **Task 2 (`S`, 4 files):** Render an optional toggleable **Matte Skull Head Proxy** icosphere in `webGpuEngine.ts` driven by `headFrame.ts`, auto-shown on `HairOnly`/`HumanoidHeadless` when `faceSource === 'none'` and toggleable in `LiveMod3dViewport.tsx` (with 5-locale i18n keys).

### Checkpoint 1: Head Frame & Skull Proxy

- [ ] `vitest` (`headFrame.test.ts`, `faceNestingBvh.test.ts`, `meshMath.test.ts`) passes
- [ ] `cargo test --lib mod_profile::tests` passes
- [ ] `tsc --noEmit` & `eslint` clean

### Phase 2 (P1): Verlet Hair & Ribbon Spring Physics + Head Collider

- [ ] **Task 3 (`M`, 2 files):** Implement pure-TS `hairSpringSolver.ts` + comprehensive unit tests (`hairSpringSolver.test.ts`): automatic trailing hair-cluster chain extraction outside the skull ellipsoid, UniVRM Verlet integration (`stiff`, `drag`, `gravity`, bone-length projection, shortest-arc `rotdiff`), dual-segment `skin_blend` (`RAMP = 0.05W`), and head sphere collider with **rigid leading-run** anti-pop guard.
- [ ] **Task 4 (`M`, 5 files):** Integrate `hairSpringSolver` into `motionController.ts` (`idle`, `orbit-drag`, `jiggle bounce`, and scripted **`head_turn`** smoothstep `+45° → -45° → 0°` physics preview) + wire **Hair Physics** toggle & **Head Turn** trigger in `LiveMod3dViewport.tsx` (`webGpuEngine.ts`, `webGpuEngineTypes.ts`, 5-locale `preview.json`).

### Checkpoint 2: Live Hair Physics

- [ ] `vitest src/features/mod-3d-viewer/` passes (including zero frame-0 pop, finite vertex bounds, head-collider pushout, and rigid-return tests)
- [ ] `tsc --noEmit`, `eslint --max-warnings=0`, `i18n:lint` pass

### Phase 3 (P2): Weiszfeld OKLab Palette Extractor & Per-Lock Strand Depth

- [ ] **Task 5 (`S`, 2 files):** Upgrade `extract_hair_palette_from_rgba` in `glossy_skin/recolor.rs` with Weiszfeld OKLab geometric median, dominant hair-cluster filtering (suppressing skin/backdrop/specular outliers), and `[shade, lit]` linear segment projection (`seg_a`), verified by TDD tests in `glossy_skin/tests.rs`.
- [ ] **Task 6 (`M`, 5 files):** Add `#[serde(default)] pub strand_depth: u8` (`0..=100`) to `RecolorParams`, apply deterministic per-UV-island micro-lightness separation (`±0.055 L`) inside `apply_oklch_recolor_with_projected_height`, regenerate Specta bindings (`bindings.gen.ts`), and add the **Strand Depth** slider to `RecolorTab.tsx` + 5-locale `common.json` + regression tests.

### Checkpoint 3: Hair Recolor Upgrades

- [ ] `cargo test --lib glossy_skin::tests` & `cargo clippy --lib -- -D warnings` pass
- [ ] `vitest src/features/mod-studio/` passes

### Phase 4 (P2): Native `.glb` Export & 3s Showcase `.webm` Recorder

- [ ] **Task 7 (`M`, 5 files):** Add typed Tauri command `save_studio_export_bytes_cmd` (extension allowlist `.glb`/`.webm`, max 128 MiB guard, atomic write; registered in `src-tauri/src/lib.rs`, whitelisted in `src-tauri/permissions/app-commands.toml`), build `glbExporter.ts` (lazy `GLTFExporter` + binary GLB chunk/JSON/BIN layout validator inspired by `hairdeck/vrm/check.py`), and add **Export GLB** button in `LiveMod3dViewport.tsx`.
- [ ] **Task 8 (`M`, 4 files):** Build `showcaseRecorder.ts` (`canvas.captureStream(30)` + `MediaRecorder` `video/webm`, 3-second 360° Turntable or Head-Turn sweep with all-frame framing and HUD suppression), wire `recordShowcaseWebm()` into `webGpuEngine.ts` + **Record Clip** button in `LiveMod3dViewport.tsx` + 5-locale `preview.json` + unit tests.

### Checkpoint 4: Export & Showcase Pipeline

- [ ] `vitest src/features/mod-3d-viewer/` & `cargo test --lib studio_cmds` pass
- [ ] `pnpm build` & `pnpm check:bundle` stay within bundle budget (confirming `GLTFExporter` is code-split)

### Phase 5 (P3): Preflight 3DMigoto Buffer Sanity Gate & Portrait Auto-Crop Cover

- [ ] **Task 9 (`S`, 3 files):** Create `body_shape/buffer_validator.rs` checking finite positions, displacement/AABB sanity vs source buffer, unit normals, and `Blend.buf` `sum(weights) ≈ 1.0` & bone-ID bounds; enforce before `write_atomic` in `deformer.rs` with TDD tests in `body_shape/tests.rs`.
- [ ] **Task 10 (`S`, 4 files):** Add `'portrait'` camera preset in `webGpuEngine.ts` using HairDeck's `crop_box(head | hair, margin=8%)` bounds via `headFrame.ts`, and expose **Portrait / Full Body** framing selector in `BatchCoverGeneratorModal.tsx` and `LiveMod3dViewport.tsx` + 5-locale i18n keys.

### Checkpoint 5: Full Verification & Post-Log

- [ ] `pnpm verify:frontend` (tsc, eslint, i18n:lint, prettier, vitest, build, bundle check) passes
- [ ] `pnpm verify:backend` (`SQLX_OFFLINE=true`, cargo fmt, clippy, cargo test) passes
- [ ] Read-only real-mod regression checks (`real_mods_audit_tests.rs`) show 0 regressions across GIMI/SRMI/ZZMI/EFMI
- [ ] Mandatory post-implementation log written to `docs/history/`

## Risks and Mitigations

| Risk                                                                               | Impact | Mitigation                                                                                                                                                                                         |
| ---------------------------------------------------------------------------------- | ------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Hair Verlet chains pulling face/hat/ear vertices on monolithic `Head` draws (GIMI) | High   | Exclude vertices inside calibrated skull ellipsoid + front face Z cone (`z > faceCenterZ + 0.15W`) + reuse `isFace` & `headMask` guards; cap max chain displacement (`<= 0.45W`).                  |
| `GLTFExporter` bloating main frontend bundle                                       | Medium | Dynamic `await import('three/examples/jsm/exporters/GLTFExporter.js')` only on button click; verify with `pnpm check:bundle`.                                                                      |
| `MediaRecorder` codec differences in Windows WebView2                              | Medium | Probe `MediaRecorder.isTypeSupported` across `video/webm;codecs=vp9`, `video/webm;codecs=vp8`, `video/webm` with clear fallback error toast if unsupported.                                        |
| Rigid `W` scaling breaking non-humanoid/creature/weapon mods                       | High   | Gate `headFrame` / skull proxy / hair Verlet strictly by `ModEntityKind` (humanoid / `HairOnly` only); skip completely on `WeaponOnly`, `PartnerOrSummon`, `CreatureOrCentaur`, `PropOrAccessory`. |
| Concurrent workspace edits in `src-tauri/`                                         | Medium | Use `--target-dir src-tauri/target/agent-verify` with `.vcpkg` env vars and avoid modifying unrelated files.                                                                                       |

## Open Questions

1. **Execution Scope:** Proceed with all 5 phases (Tasks 1–10) in one structured run, or execute Phase 1+2 (P1) first and pause for live 3D visual check before Phase 3–5?
2. **WebM vs GLB Export Location:** Should **Export GLB** and **Record Showcase (.webm)** live in the `LiveMod3dViewport` bottom toolbar (compact export menu) so they work in both **Mod Studio** and **3D Preview**, or only inside **Mod Studio**? _(Recommended: compact Export dropdown in `LiveMod3dViewport` toolbar so both surfaces benefit.)_
