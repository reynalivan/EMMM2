# EMMM landing page

Static Astro site for **EMMM — 3DMigoto Mods Studio**. It is independent of the Tauri frontend.

```powershell
cd landing
pnpm install --frozen-lockfile
pnpm dev
pnpm build
```

The site uses the dealt `green-black-bone` palette (`#161c1a` / `#1f2725`, ink `#e3e2da`, accent `#9fc7b8`), `Outfit` + `DM Mono` typography, and `design-taste-frontend` layout/motion/moment assets under `public/assets/`. Scroll moments (`iris-opens` and `giant-type-pass`) fall back cleanly to static layouts on mobile and reduced-motion preferences.

The Astro `site` and `base` settings target `https://reynalivan.github.io/EMMM2/`. Asset paths inside `src/pages/index.astro` are relative (`./assets/`, `./screenshots/`) so both GitHub Pages subpaths and local static checks resolve identically.

## Application screenshots

Images in `public/screenshots/` are optimized WebP captures produced from the native Tauri app via `tests/e2e/capture/landing.capture.ts` and `tests/e2e/capture/crop-landing-screenshots.py`. Raw captures stay out of version control.

- **Mods Studio & 3D Viewer:** `mods-studio-hero.webp`, `mods-studio-recolor.webp`, `mods-studio-parts.webp`, `mods-studio-doctor.webp`, `mods-studio-aether.webp`, `viewer-3d-lighting.webp`, `viewer-3d-toggles.webp` (captured from isolated temp copies of SFW mods with originals untouched)
- **Discover & Browser:** `discover-gamebanana.webp` (anonymized artwork/titles/authors over the native Discover layout), `browser-downloads.webp`
- **Library & Collections:** `workspace-library.webp`, `dashboard-play.webp`, `mod-inbox.webp`, `smart-classification.webp`, `nested-subfolders.webp`, `collections-safe-mode.webp`, `collection-switch-preview.webp`, `home-key-mapping.webp`, `switch-controls.webp`, `switch-bulk-actions.webp`, `pin-mod-menu.webp`, `favorites-filters.webp`, `search-filters.webp`, `paste-thumbnail.webp`
- **Diagnostics & Setup:** `diagnostics.webp`, `storage-optimizer.webp`, `settings-catalog.webp`, `settings-hotkeys.webp`, `setup-games.webp`, `setup-xxmi-welcome.webp`

The sample library (`Studio Library` / `Aster`) is fictional. Real mod preview screenshots use [Afterlife Riff Hu Tao by Dasbirb](https://gamebanana.com/mods/562439) (isolated read-only temp copy) for demonstration only and are not bundled with EMMM.
