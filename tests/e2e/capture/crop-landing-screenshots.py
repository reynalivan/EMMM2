"""Publish native landing screenshots and focused feature crops."""

from pathlib import Path

from PIL import Image


ROOT = Path(__file__).resolve().parents[3] / "landing"
REPO_ROOT = Path(__file__).resolve().parents[3]
RAW = ROOT / ".screenshots"
PUBLIC = ROOT / "public" / "screenshots"
README_IMAGES = REPO_ROOT / "docs" / "images" / "readme"

CROPS = {
    "hero-mod-grid": ("workspace-library", (330, 155, 1580, 600)),
    "hero-collections": ("collections-safe-mode", (220, 185, 1775, 850)),
    "switch-toggle-detail": ("switch-controls", (1040, 330, 1570, 570)),
    "switch-bulk-detail": ("switch-bulk-actions", (625, 1130, 1130, 1240)),
    "quick-play-focus": ("dashboard-play", (220, 185, 405, 355)),
    "game-settings-focus": ("setup-games", (670, 180, 1330, 850)),
    "setup-xxmi-actions": ("setup-xxmi-welcome", (540, 790, 1460, 1120)),
    "home-key-mapping-focus": ("home-key-mapping", (245, 825, 1725, 1190)),
    "hotkey-settings-focus": ("settings-hotkeys", (650, 100, 1585, 815)),
    "settings-catalog-focus": ("settings-catalog", (660, 100, 1590, 585)),
    "metadata-filters-focus": ("search-filters", (0, 80, 330, 550)),
}
FULL_CAPTURES = (
    "browser-downloads",
    "collection-switch-preview",
    "collections-safe-mode",
    "dashboard-play",
    "diagnostics",
    "discover-gamebanana",
    "efmi-library",
    "favorites-filters",
    "gimi-library",
    "history-checkpoints",
    "home-key-mapping",
    "mod-health-details",
    "mod-inbox",
    "mods-studio-aether",
    "mods-studio-body-shape",
    "mods-studio-body-shape-before",
    "mods-studio-doctor",
    "mods-studio-hero",
    "mods-studio-parts",
    "mods-studio-parts-after",
    "mods-studio-recolor",
    "mods-studio-skin",
    "mods-studio-wet",
    "mods-studio-wet-before",
    "nested-subfolders",
    "paste-thumbnail",
    "pin-mod-menu",
    "search-filters",
    "settings-hotkeys",
    "settings-keyviewer",
    "settings-catalog",
    "setup-games",
    "setup-xxmi-welcome",
    "smart-classification",
    "srmi-library",
    "storage-optimizer",
    "storage-optimizer-archive",
    "storage-optimizer-cleanup",
    "storage-optimizer-optimize",
    "switch-bulk-actions",
    "switch-controls",
    "viewer-3d-lighting",
    "viewer-3d-lighting-sunset",
    "viewer-3d-toggles",
    "workspace-library",
    "wwmi-rover-male",
    "zzmi-library",
)
README_MAP = {
    "mods-studio-hero": "mods-studio.webp",
    "viewer-3d-lighting": "viewer-3d-lighting.webp",
    "discover-gamebanana": "discover-gamebanana.webp",
    "workspace-library": "mod-library.webp",
    "collections-safe-mode": "collections-safe-mode.webp",
    "smart-classification": "smart-classification.webp",
    "storage-optimizer": "storage-optimizer.webp",
}


def main() -> None:
    PUBLIC.mkdir(parents=True, exist_ok=True)
    README_IMAGES.mkdir(parents=True, exist_ok=True)
    for name in FULL_CAPTURES:
        raw_path = RAW / f"{name}.png"
        if not raw_path.exists():
            print(f"Skipping missing capture: {raw_path}")
            continue
        with Image.open(raw_path) as image:
            out_path = PUBLIC / f"{name}.webp"
            image.save(out_path, format="WEBP", quality=84, method=6)
            if name == "workspace-library":
                image.save(PUBLIC / "aster-costume-grid.webp", format="WEBP", quality=84, method=6)
            if name == "mod-inbox":
                image.save(PUBLIC / "mod-inbox-sample.webp", format="WEBP", quality=84, method=6)
            if name == "storage-optimizer":
                image.save(PUBLIC / "storage-optimizer-sample.webp", format="WEBP", quality=84, method=6)
            if name in README_MAP:
                image.save(README_IMAGES / README_MAP[name], format="WEBP", quality=84, method=6)
    for name, (source, box) in CROPS.items():
        source_path = RAW / f"{source}.png"
        if not source_path.exists():
            continue
        with Image.open(source_path) as image:
            if box[2] > image.width or box[3] > image.height:
                print(f"Skipping crop {name}: exceeds {source_path} ({image.size})")
                continue
            image.crop(box).save(PUBLIC / f"{name}.webp", format="WEBP", quality=84, method=6)


if __name__ == "__main__":
    main()
