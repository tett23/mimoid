//! The Lean files that come with mimoid: the meaning of mCore and the lemmas about it.

/// The name and the text of each module, in the order to read them.
pub(crate) const MODULES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/library.rs"));

/// The module with `Computes`, `ComputesSeq`, and `PartiallyComputes`.
pub(crate) const SPEC_MODULE: &str = "Mimoid.Spec";
