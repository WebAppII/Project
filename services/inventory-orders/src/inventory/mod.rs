//! Session inventory provisioning and seat availability,
//! organised by feature (L06, L10).

mod dto;
pub(crate) mod http;
mod ports;
mod service;
mod store;
mod validation;

// Holds reads the session configuration through the inventory feature (L06).
pub(crate) use dto::SessionInventory;

#[cfg(test)]
mod tests;

// Expose persistence helpers only to tests outside this feature.
#[cfg(test)]
pub(crate) use self::store::{configuration, insert_configuration};
