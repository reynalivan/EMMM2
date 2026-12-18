# Privacy Policy

EMMM is a local-first Windows desktop application. Your mod library, thumbnails, SQLite index, backups, and settings are stored locally on your computer.

## Opt-In Diagnostics (Off by Default)

Remote diagnostics are **disabled by default** (`telemetry_enabled = false`) and are only sent if:

1. The release build includes optional Grafana Cloud observability credentials (`EMMM_GRAFANA_OTLP_METRICS_ENDPOINT` / `VITE_GRAFANA_FARO_URL`), **and**
2. You explicitly enable diagnostics in **Settings** (or trigger a one-time error report).

When enabled, EMMM sends only bounded, non-identifying technical data:

- **Native aggregate metrics (OTLP):** Queued in a 7-day UTC window and sent at startup and once every 24 hours while the app remains open. Attributes are strictly limited to `release`, `operation`, `outcome`, and `error_code`.
- **Frontend UI errors (Grafana Faro):** Uses 10% volatile session sampling with persistent sessions disabled. Console capture, browser performance instrumentation, and CSP instrumentation are disabled. Default page/browser metadata and route paths are filtered out. Distributed HTTP tracing is disabled unless explicitly enabled at build time (`VITE_GRAFANA_FARO_TRACING_ENABLED=true`).

**Not collected:** File paths, mod or game names/IDs, URLs, raw error messages, installation/user IDs, diagnostic hashes, or personal information. EMMM has no background collector proxy, no polling loop, and no automatic GitHub issue creation.

For technical details, see [`docs/observability/grafana-cloud-free.md`](docs/observability/grafana-cloud-free.md).

## Other Network Connections

EMMM initiates network requests only for the following features:

- **Application updates:** Checks `https://github.com/reynalivan/EMMM2/releases/latest/download/latest.json` for signed MSI updates.
- **Catalog pack import/update (user-initiated):** Connects to GitHub Releases (`api.github.com` and GitHub release asset hosts) when you import or check for updates to a catalog pack.
- **Built-in mod browser & adblock lists (optional, user-initiated):** Connects to sites you navigate to and downloads filter lists from `https://easylist.to/` when using the integrated browser.

## Data Sharing and Retention

EMMM does not sell, rent, or trade user data, and does not include advertising or third-party behavioral trackers. Opt-in diagnostics sent to Grafana Cloud are retained only according to the configured Grafana Cloud Free retention policy.

## Your Choices

- Leave diagnostics turned off in **Settings** to avoid sending any telemetry.
- Delete local application data and logs at any time from your OS app data directory.

## Contact

For privacy questions or removal requests, contact `reynal.ivando@gmail.com` or open an issue at <https://github.com/reynalivan/EMMM2/issues>.
