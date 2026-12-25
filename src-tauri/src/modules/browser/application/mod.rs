pub mod browser;

pub use crate::modules::browser::domain::browser::DiscoverDownloadMeta;
pub use browser::browser_service::get_downloads_root_for_game;
pub use browser::download_handler::start_concurrent_download_with_provenance;
pub use browser::download_service::{
    gamebanana_provenance_for_source_path, get_download_by_id, list_known_gamebanana_mod_ids,
    BrowserDownloadDto, BrowserGameBananaProvenance,
};
