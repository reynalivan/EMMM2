# EMMM2 Backend Architecture & AI Index (AGENT.md)

> **[CRITICAL AI INSTRUCTION]**
> You are reading the Architectural Compass for the EMMM2 Backend.
> **Rule of Maintenance:** If you (the AI Agent) implement a new module, remove an old one, or significantly alter a data flow, you **MUST** update this file (and `docs/knowledge/backend-data-flows.md` for flow details) to reflect the new reality.

## 1. System Paradigm

EMMM2's backend is a **Modular Monolith** using **Strict Vertical Slices**.

- **No Horizontal Layers:** We do not use global `services/`, `repo/`, or `domain/` folders. Everything is grouped by business capability (features).
- **Strict Encapsulation:** Internal module layers (`domain`, `application`, `adapters`) are explicitly marked as `pub(crate)` in `mod.rs`.
- **The API Boundary:** Modules can **only** communicate with each other or expose functions to integration tests via their explicit `api.rs` facade. Never bypass `api.rs`.
- **Tauri Segregation:** Tauri IPC endpoints live exclusively inside `adapters/tauri/`. Core business logic (`application/`) must never import or depend on `tauri`.
- **Atomic Operations:** Direct filesystem manipulation by the frontend is forbidden. All disk writes and structural changes must go through the single app-managed `MutationCoordinator`. It owns the shared `OperationLock`, persistent operation journal, and active task registry; production command state must never manage or inject a second `OperationLock`.

## 2. Core Topology

- `src/modules/` -> The 19 Vertical Slices (The heart of the application).
- `src/platform/` -> Cross-cutting infrastructure (Filesystem wrappers, OS-level recycle bin, OperationLocks).
- `src/pipeline/` -> Complex orchestrators that span across multiple modules (e.g., Collection Apply Pipeline).
- `src/shared/` -> Global primitives, error definitions, and synchronous types.

## 3. Module Index (The 19 Slices)

1. **`automation`**: Owns global hotkeys, preset/Safe Mode actions and KeyViewer generation.
2. **`browser`**: Internal web browser integration and scraping logic.
3. **`catalog`**: Master DB logic, object tracking, and metadata taxonomy.
4. **`collections`**: Loadout snapshots and preset management (diffing applied states).
5. **`dashboard`**: Analytics, application telemetry, and overview statistics.
6. **`discover`**: GameBanana catalog browsing, thumbnail caching, update checking, and mod backfill.
7. **`duplicates`**: Deep-scanning engine for finding redundant files across mod folders (Epic 9).
8. **`games`**: Game configuration management, executable paths, and registry logic.
9. **`history`**: Action history logs and rollback checkpoints.
10. **`ingestion`**: Import queue, background ZIP/RAR extraction, and drop-zone handling (Epic 5).
11. **`library`**: Disk-direct views of mod folders, basic mod manipulation, and read-only Mod Health analysis.
12. **`matching`**: Deep/Fuzzy matching engine bridging local folders to Master DB taxonomy (Epic 4).
13. **`mcp`**: Local AI Assistant Bridge (Model Context Protocol JSON-RPC 2.0 over stdio via `emmm-mcp` binary, read-only SQLite/FS tools, and guarded Windows Named Pipe mutation bridge routed through `MutationCoordinator`).
14. **`mutation`**: The engine room. Houses the `MutationCoordinator`, operation journaling, and recovery systems.
15. **`reconciliation`**: Disk-to-DB syncing. Runs silently to fix discrepancies and handles 'Safe Mode' transitions (Epic 7).
16. **`settings`**: App-level configuration and global preferences.
17. **`system`**: Bootstrap routines, logging, themes, application lifecycle, and the shared game process/focus detector used by runtime hotkeys and KeyViewer maintenance.
18. **`updates`**: Upstream update checkers for both the app and installed mods.
19. **`workspace`**: The active mod routing, file watcher lifecycle, and live grid logic.

## 4. Key Data Flows (Routing Index)

Detailed invariants live in [docs/knowledge/backend-data-flows.md](../docs/knowledge/backend-data-flows.md) — read the matching section before editing a domain:

| Domain                         | Core Invariant                                                                                                                                                   | Reference                                                                                                          |
| ------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------ |
| **IPC & Explorer**             | Typed Specta IPC only (no React `plugin-fs`); cursor-paged LRU explorer (`<=200`); shared `workspace::api` disabled-ancestor predicate                           | [§1](../docs/knowledge/backend-data-flows.md#1-ipc-persistence--explorer-boundaries)                               |
| **Mutation & Recovery**        | Single `MutationCoordinator` lease, pre-wait native identity proof, atomic no-overwrite, 4/game immutable cap, Format-4 journal (never rollback `DiskCommitted`) | [§2](../docs/knowledge/backend-data-flows.md#2-mutation-ownership-locks--recovery)                                 |
| **Watcher & Activation**       | Activation coordinator owns `notify-rs`; `settings::set_active_game` owns monotonic handoff; in-memory authority tokens; onboarding `session:game` pass          | [§3](../docs/knowledge/backend-data-flows.md#3-watcher-authority-activation--onboarding)                           |
| **Toggles & Projection**       | Disk-first `DiskCommitted` ack; direct prefix toggles bypass ordinary dirt; coalesced per-game projection worker; bounded census (`<=4` roots, `<=64`-row batch) | [§4](../docs/knowledge/backend-data-flows.md#4-toggles-indexing--projection)                                       |
| **Runtime & KeyViewer**        | Latest-wins async `runtime_sync` queue; `Arc`-shared warm caches; reload debt settled only by guarded `SendInput` or confirmed-stopped sync                      | [§5](../docs/knowledge/backend-data-flows.md#5-runtime-sync-hotkeys-keyviewer--overlay)                            |
| **Catalog, Import & Discover** | Ed25519-verified packs; `compress-tools` staging pipeline -> `Matching` -> `Mutation`; identity-bound import recovery; WebView2 Discover downloads               | [§6](../docs/knowledge/backend-data-flows.md#6-catalog-matching-ingestion--discover)                               |
| **Collections & Storage**      | Receipted apply (`mutation_projection_receipts`); canonical conflict/duplicate validation; mutex-guarded Storage Optimizer; read-only randomizer roll            | [§7](../docs/knowledge/backend-data-flows.md#7-collections-conflicts-duplicates-storage--randomizer)               |
| **Games, UI & ModProfile**     | Bounded read-only game discovery; physical-ID thumbnail LRU; epoch-gated diagnostics; private read-only E2E audit guards; 4-stage `ModProfile V3` LRU            | [§8](../docs/knowledge/backend-data-flows.md#8-games-previews-themes-updater-diagnostics-health-audit--modprofile) |
