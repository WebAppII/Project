//! Rejected lifecycle transitions (L08, L16).

/// A transition that the lifecycle does not allow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct IllegalTransition<S> {
    pub from: S,
    pub to: S,
}
