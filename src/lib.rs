//! A solver for the Galaxies (Tentai Show) puzzle: SAT with a connectivity
//! theory.

pub mod assist;
pub mod domains;
pub mod engine;
pub mod formats;
pub mod generate;
#[cfg(feature = "sat")]
pub mod encoding;
pub mod puzzle;
pub mod search;
#[cfg(feature = "sat")]
pub mod solve;
#[cfg(feature = "sat")]
pub mod theory;
