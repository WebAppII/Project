//! Domain types of Inventory & Orders (L15, L16).
//!
//! Newtypes distinguish identifiers, and enums define the states of holds and orders (L08).
//! `HoldState` controls whether a hold can be converted into an order.
//! Holds and orders are serialized for API responses and stored snapshots.

mod hold;
mod identifiers;
mod money;
mod order;
mod transition;

pub(crate) use hold::*;
pub(crate) use identifiers::*;
pub(crate) use money::Money;
pub(crate) use order::*;
pub(crate) use transition::IllegalTransition;

#[cfg(test)]
mod tests;
