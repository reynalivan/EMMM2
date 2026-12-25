# EMMM2 Agent Guide

See the canonical guides in this repository:

- Frontend & repo conventions: [AGENT.md](./AGENT.md)
- Rust backend vertical-slice architecture: [src-tauri/AGENT.md](./src-tauri/AGENT.md)
- Core rules: `.agent/rules/project_core.md` and `.agent/rules/post_log.md`
- Package manager: **pnpm ONLY**.
- Verification: `pnpm verify:frontend` and `pnpm verify:backend` (runs with `SQLX_OFFLINE=true`).
