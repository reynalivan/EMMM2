# Todo: HairDeck High-Impact Adoptions for EMMM2

Plan: [tasks/plan.md](./plan.md) · Post-Log: [docs/history/202612270006-adopt-hairdeck-high-impact-features.md](../docs/history/202612270006-adopt-hairdeck-high-impact-features.md)

## Status: COMPLETE (All 5 Phases / 10 Tasks Verified)

- [x] **Task 1:** Face-Width (`W`) canonical head frame (`headFrame.ts`, `faceNestingBvh.ts`, `mesh_topology.rs`)
- [x] **Task 2:** Toggleable Matte Skull Head Proxy (`webGpuEngine.ts`, `LiveMod3dViewport.tsx`, 5-locale `preview.json`)
- [x] **Task 3:** Pure-TS Verlet hair spring solver (`hairSpringSolver.ts` + tests)
- [x] **Task 4:** Wired Hair Sway, Orbit-drag impulse & `Head Turn` (`motionController.ts`, `webGpuEngine.ts`, `LiveMod3dViewport.tsx`)
- [x] **Task 5:** Weiszfeld OKLab palette extractor with sky/skin outlier filter (`recolor.rs` + tests)
- [x] **Task 6:** Per-lock `strand_depth` BE + Specta + UI slider + `presetStorage.ts` persistence
- [x] **Task 7:** Typed `save_studio_export_bytes_cmd` + lazy `GLTFExporter` + GLB validator (`glbExporter.ts`)
- [x] **Task 8:** 3-second Showcase `.webm` recorder (`showcaseRecorder.ts`, `LiveMod3dViewport.tsx`)
- [x] **Task 9:** Preflight 3DMigoto buffer sanity validator before `write_atomic` (`buffer_validator.rs`, `deformer.rs`)
- [x] **Task 10:** Portrait auto-crop preset & Batch Cover framing mode (`webGpuEngine.ts`, `BatchCoverGeneratorModal.tsx`)

### Final Verification Checkpoints

- [x] Rust unit tests (`mod_profile`, `mesh_topology`, `glossy_skin`, `body_shape`, `studio_cmds`, `specta`): **119 passed / 0 failed**
- [x] `specta_tests::export_bindings`: **PASS** (`bindings.gen.ts` updated with `RecolorParams.strand_depth` & `saveStudioExportBytesCmd`)
- [x] `tsc --noEmit`, `eslint --max-warnings=0`, `i18n:lint`, `prettier --check`: **PASS**
- [x] Vitest (`src/features/mod-3d-viewer/` & `src/features/mod-studio/`): **24/25 passed initially + 3/3 targeted rerun PASS after `ZZMI Anby` fix**
- [x] `pnpm build && pnpm check:bundle`: **PASS (`Bootstrap JS: 1207 KB`)**
