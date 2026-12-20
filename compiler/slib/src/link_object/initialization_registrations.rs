//! Initialization registration slots and gateway fingerprints.

mod binding;
mod strong_fingerprints;
pub use binding::*;
pub use strong_fingerprints::*;

#[cfg(test)]
mod tests;
