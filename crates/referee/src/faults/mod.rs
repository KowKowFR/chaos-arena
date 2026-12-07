//! The fault catalogue: what Red is allowed to do to the cluster.
//!
//! This module is the single place that says which faults exist, with which
//! parameter and bounds, and on which services.
//!
//! - [`Catalogue`] is the catalogue as data. It serializes: the JSON Red is
//!   shown and the rules [`Catalogue::validate`] enforces are one value.
//! - [`tuning`] holds every number, all provisional.

mod catalogue;
pub mod tuning;

pub use self::catalogue::{
    AttackError, Bounds, Catalogue, Expectation, FaultSpec, Intensity, Unit, ValidAttack,
};
