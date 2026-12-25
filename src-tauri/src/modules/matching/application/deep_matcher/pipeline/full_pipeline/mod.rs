//! Full-scoring pipeline, split by concern. Public API is unchanged.

mod full_match;
pub(super) mod scoring_stages;

pub use full_match::*;

#[cfg(test)]
#[path = "../../tests/pipeline/full_pipeline_tests.rs"]
mod full_pipeline_tests;
