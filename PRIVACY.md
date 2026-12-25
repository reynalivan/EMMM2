# Privacy Policy

Last updated: December 2026

EMMM is a local-first, offline-capable Windows desktop app. Your mod library, thumbnails, SQLite index, backups, notes, hotkeys, and settings stay on your computer.

EMMM has no account registration, no login, no cloud accounts, and no central user server. We never upload your mod files. If you sign in to a third-party website such as GameBanana inside the built-in browser, that account and its data are governed by that website and sit outside EMMM's scope.

## Opt-in diagnostics

Remote diagnostics are off by default (`telemetry_enabled = false`). EMMM sends them only if the release build includes optional Grafana Cloud credentials (`EMMM_GRAFANA_OTLP_METRICS_ENDPOINT` or `VITE_GRAFANA_FARO_URL`) and you turn diagnostics on in Settings or confirm a one-time crash report.

When enabled, EMMM sends only bounded, non-identifying technical data:

- Native aggregate metrics (OTLP) are queued in a 7-day UTC window and sent at startup and once every 24 hours while the app stays open. Attributes are limited to `release`, `operation`, `outcome`, and `error_code`.
- Frontend UI errors (Grafana Faro) use 10% volatile session sampling with persistent sessions disabled. Console capture, browser performance instrumentation, and CSP instrumentation are disabled. Default page metadata, browser metadata, and route paths are filtered out. Distributed HTTP tracing stays off unless enabled at build time (`VITE_GRAFANA_FARO_TRACING_ENABLED=true`).

Turning diagnostics off clears the local queue.

EMMM does not collect file paths, mod or game names, IDs, URLs, raw error messages, installation or user IDs, diagnostic hashes, website data, or personal information. There is no background collector proxy, no polling loop, and no automatic GitHub issue creation. Technical details live in [`docs/observability/grafana-cloud-free.md`](docs/observability/grafana-cloud-free.md).

## Network connections you initiate

EMMM makes external requests only when you enable or trigger a feature that needs them:

- Application updates check `https://github.com/reynalivan/EMMM2/releases/latest/download/latest.json` for signed updater metadata and MSI releases.
- Discover and Auto-Check Updates connect to GameBanana's official public API (`https://gamebanana.com/apiv11`) and mod or CDN download hosts when you browse, install mods, or check linked mods for updates. EMMM limits concurrency (3 requests at a time), spaces requests by at least 200 ms, uses a 12-second timeout, and honors `Retry-After` cooldowns (15s rate-limit default, 20s server-error default, up to 120s) to prevent spam and API abuse. EMMM does not share your local mod library, settings, or personal data with GameBanana. Please review GameBanana's own privacy policy and terms, as they are outside EMMM's scope.
- Catalog pack import and update connect to GitHub Releases (`api.github.com` and release asset hosts) when you import or check updates for an installed pack.
- The built-in browser connects to websites you open and can download filter lists (`easylist.txt` and `easyprivacy.txt`) from `https://easylist.to/`. Third-party sites apply their own privacy policies and cookie rules.
- Optional helper downloads, 3D base face assets, and AI translation or assistant endpoints run only when you trigger or configure them. Content sent to a third-party AI provider using your own API key is governed by that provider's privacy policy and terms.

## Credentials, built-in browser, and local MCP

Optional tokens, PIN hashes, and AI API keys stay on your device. They are excluded from portable profile exports and redacted from support bundles. EMMM never logs raw API tokens, passwords, or payment details in plain text.

Discover's built-in browser uses a separate local WebView2 profile. Session cookies remain local; EMMM does not read or transmit website passwords, cookies, OAuth tokens, or form contents. EMMM saves only the download URLs, filenames, sizes, and local destination paths needed to manage your queue and imports.

The optional local MCP bridge (`emmm-mcp`) is off by default and runs over local stdio/loopback IPC for AI clients you choose. You can review or clear its audit log in Settings.

## Data sharing, retention, deletion, and children's privacy

EMMM does not sell, rent, or trade user data, and includes no ads or third-party behavioral trackers. Opt-in diagnostics sent to Grafana Cloud follow the retention policy of the configured Grafana Cloud Free workspace.

EMMM is not directed at children under 13 (or the minimum age required by local law) and does not knowingly collect personal data from them.

You control your local data. From Settings or Windows, you can:

- Keep diagnostics off (turning them off clears the local queue).
- Clear thumbnail caches, translation caches, download history, browser data, learned hashes, and MCP audit logs.
- Review support bundles manually before sharing them.
- Delete mods to the Windows Recycle Bin where supported, reset the local SQLite index without deleting mod folders, or remove the app data directory.

## Related documents and contact

- Terms of Use: [TERMS.md](TERMS.md)
- Code Signing Policy: [SIGNING_POLICY.md](SIGNING_POLICY.md)
- Security and AV Policy: [security/README.md](security/README.md)

For privacy questions or removal requests, email `reynal.ivando@gmail.com` or open an issue at <https://github.com/reynalivan/EMMM2/issues>.
