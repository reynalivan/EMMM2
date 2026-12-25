# Terms of Use

Last updated: December 2026

By downloading, installing, or using EMMM (3DMigoto Mods Studio), you agree to these Terms of Use.

## 1. Independent free software

EMMM is a free, independent Windows desktop utility licensed under [GPL-3.0-only](LICENSE). It is not affiliated with, endorsed by, or sponsored by any game developer, publisher, mod loader team, or mod platform, including GameBanana.

We do not sell EMMM. If anyone charges money, a subscription, or a license fee to download or unlock it, that offer is unauthorized and likely a scam. We only accept voluntary donations through [Ko-fi](https://ko-fi.com/reynalivan). Donations are optional, non-refundable, and do not grant priority support, custom features, or ownership rights.

GPL-3.0 allows third parties to redistribute modified source code under its terms, but the official EMMM project never charges for downloads. Third-party forks must not represent themselves as the official EMMM release.

### Official channels

The only official EMMM channels are:

- Source and releases: <https://github.com/reynalivan/EMMM2>
- Landing page: <https://reynalivan.github.io/EMMM2/>
- Voluntary donations: <https://ko-fi.com/reynalivan>
- Contact: `reynal.ivando@gmail.com`

Downloads, sites, or accounts outside these channels are not operated or endorsed by this project.

## 2. Scope of use and user responsibility

EMMM organizes, inspects, previews, backs up, edits, and toggles local mod folders compatible with 3DMigoto and XXMI loaders (GIMI, SRMI, ZZMI, WWMI, and EFMI). It does not inject DLLs or modify game process memory.

EMMM uses GameBanana's official public API (`https://gamebanana.com/apiv11`) for Discover and update checks. To respect GameBanana's servers and prevent abuse, EMMM caps concurrent API requests (3 at a time), enforces a minimum 200 ms interval between requests, and applies automatic cooldowns honoring `Retry-After` headers. We do not share your local mod library or personal data with GameBanana, and you should review GameBanana's own terms and privacy policy since they are outside our scope. You must not modify EMMM to spam, scrape aggressively, bypass rate limits, or violate GameBanana's terms.

You are responsible for:

- Using EMMM only with games, mods, accounts, and assets you are permitted to use.
- Following the terms and rules of each game, website, platform, and third-party tool.
- Checking third-party mods, archives, scripts, INI or shader patches, and executables for safety before installing or running them.
- Downloading EMMM only from official [GitHub Releases](https://github.com/reynalivan/EMMM2/releases) and checking `SHA256SUMS.txt` while `.msi` installers remain unsigned.

### No mod hosting, creation, or game assets

EMMM is strictly a local utility for organizing and editing files you already keep on your own computer for use with 3DMigoto and XXMI loaders. We do not create, host, sell, mirror, or redistribute mod files, textures, 3D models, shaders, game clients, or proprietary game assets.

We do not bundle copyrighted game or character assets (such as raw textures, extracted 3D base meshes or faces, or `.dds`/`.buf` files) in the repository or `.msi` releases. EMMM also does not include a built-in catalog pack; catalog packs are separate, optional, and installed by the user from external sources.

EMMM does not bypass DRM, inject DLLs, read or modify game process memory, or connect to official game servers. References to game titles, characters, or loaders exist solely to identify compatibility with user-owned folders. EMMM has no affiliation with any game developer, publisher, or rights holder.

### Age limits, NSFW content, and Safe Mode

EMMM includes optional NSFW visibility toggles and Safe Mode filtering. If you view or manage adult content, you must meet the legal age requirement (18+ or the age of majority in your jurisdiction) and follow local laws.

EMMM has zero tolerance for sexually explicit or NSFW content involving minors or characters depicted as minors. Third-party mod content and character depictions come solely from external sources and remain the responsibility of the creator, hosting platform, and user. Safe Mode and NSFW filters rely on third-party tags, metadata, and manual markings. They work on a best-effort basis and are not guaranteed to catch every adult or prohibited item. If you encounter prohibited content referenced in our repository, catalog metadata, or screenshots, report it to `reynal.ivando@gmail.com` or the original hosting platform for removal.

## 3. Filesystem changes, backups, and data loss

EMMM works directly on your local mod library. Features can rename folders (such as adding or removing the `DISABLED ` prefix), write `info.json` metadata, patch INI files, resize textures, archive mods, or delete files.

EMMM includes backup and auto-backup features for supported edits (such as Mod Studio, texture, and INI changes) and uses the Windows Recycle Bin where possible. Even so, back up your mod library and any irreplaceable files yourself before editing, optimizing, updating, or cleaning up mods.

EMMM, its maintainers, and its contributors are not responsible for broken, corrupted, missing, or lost mods. You use filesystem-modifying features at your own risk.

## 4. Automated helpers, elevated launches, and local MCP

Tools such as Auto-Fix, Mod Studio material and mesh edits, Texture Optimizer, Safe Mode, and Catalog matching change files or state on your computer. Review their previews and outputs before relying on them.

Running loaders or external tools as Administrator triggers standard Windows UAC prompts only when required by the executable you configured.

The optional local MCP bridge (`emmm-mcp`) is off by default. If you enable it or allow mutations, you are responsible for actions taken by connected local AI clients.

## 5. Intellectual property, trademarks, and takedown requests

EMMM source code is licensed under [GPL-3.0-only](LICENSE). Third-party libraries, reference tables, and adapted patterns remain under their own licenses as listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

Mods, textures, models, artwork, game assets, and trademarks (including game, character, loader, and platform names such as GameBanana) belong to their respective authors and owners. Do not redistribute third-party content in violation of its original license or platform rules.

If you are a copyright holder or mod author and believe a sample screenshot, metadata entry, or link in this repository or its landing page infringes your rights, email `reynal.ivando@gmail.com` or open an issue at <https://github.com/reynalivan/EMMM2/issues> so we can review and remove it.

## 6. Warranty disclaimer and limitation of liability

EMMM is provided "as is" and "as available," without warranties of any kind, express or implied, including merchantability, fitness for a particular purpose, uninterrupted operation, or error-free results.

To the maximum extent permitted by applicable law, EMMM's maintainers and contributors are not liable for:

- Broken, corrupted, missing, or lost mods, or any local data loss.
- Computer, operating system, GPU, driver, or hardware problems, including crashes, overheating, disk usage, or issues involving hardlinks, archive extraction, 3D WebGPU rendering, or large texture processing.
- Game account penalties, suspensions, or permanent bans resulting from anti-cheat systems or violations of game terms.
- Malware, malicious scripts, or damage caused by third-party mods, external loaders, or unofficial installers.
- Any direct, indirect, incidental, or consequential damages arising from using EMMM or third-party content.

## 7. Updates, discontinuation, license precedence, and severability

We may update these Terms as features or legal requirements change, commit updates to this repository, and include them in future releases. Continuing to use updated versions means you accept the revised Terms.

As a voluntary open-source project, we may change, pause, or discontinue any feature, update channel, or the project itself at any time without notice or maintenance obligation. For the source code, [LICENSE](LICENSE) (GPL-3.0-only) takes precedence over these Terms if there is any conflict. If any provision is unenforceable under applicable law, the remaining provisions stay in effect.

## Related documents and contact

- Privacy Policy: [PRIVACY.md](PRIVACY.md)
- Code Signing Policy: [SIGNING_POLICY.md](SIGNING_POLICY.md)
- License: [LICENSE](LICENSE)
- Third-Party Notices: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)
- Security and AV Policy: [security/README.md](security/README.md)

For questions, email `reynal.ivando@gmail.com` or open an issue at <https://github.com/reynalivan/EMMM2/issues>.
