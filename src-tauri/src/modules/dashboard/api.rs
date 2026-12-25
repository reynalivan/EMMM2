pub(crate) use super::adapters::sqlite::dashboard::fetch_game_stats;
pub(crate) use super::application::dashboard::get_active_keybindings_service;
pub use super::domain::dashboard::DashboardStats;

#[cfg(debug_assertions)]
pub mod testing {
    pub mod adapters {
        pub use super::super::super::adapters::*;
    }
    pub mod domain {
        pub use super::super::super::domain::*;
    }
}
