#[cfg(test)]
pub(crate) use super::adapters::sqlite;
pub use super::adapters::sqlite::browser::fail_interrupted_downloads;
pub use super::application::browser::browser_service::BrowserAdblockState;
pub use super::application::*;

#[cfg(debug_assertions)]
pub mod testing {
    pub mod adapters {
        pub use super::super::super::adapters::*;
    }
    pub mod domain {
        pub use super::super::super::domain::*;
    }
    pub mod application {
        pub use super::super::super::application::*;
    }
}
