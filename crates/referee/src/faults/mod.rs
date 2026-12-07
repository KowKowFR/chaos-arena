//! The fault catalogue: what Red is allowed to do to the cluster.
//!
//! This module is the single place that says which faults exist, with which
//! parameter and bounds, on which services, and what each becomes in
//! Kubernetes.
//!
//! - [`Catalogue`] is the catalogue as data. It serializes: the JSON Red is
//!   shown and the rules [`Catalogue::validate`] enforces are one value.
//! - [`chaos`] builds the Chaos Mesh objects of the six faults that are
//!   injected with one.
//! - [`tuning`] holds every number, all provisional.

mod catalogue;
pub mod chaos;
pub mod tuning;

pub use self::catalogue::{
    AttackError, Bounds, Catalogue, Expectation, FaultSpec, Intensity, Unit, ValidAttack,
};
pub use self::chaos::ChaosFault;
