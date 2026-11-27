//! A solver for the Galaxies (Tentai Show) puzzle: SAT with a connectivity
//! theory.

pub mod domains;
#[cfg(feature = "sat")]
pub mod encoding;
pub mod puzzle;
#[cfg(feature = "sat")]
pub mod solve;
#[cfg(feature = "sat")]
pub mod theory;
