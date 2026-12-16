//! Session inventory provisioning and seat availability, grouped by feature (L06).

pub(crate) mod http;
mod persistence;
pub(crate) mod ports;
pub(crate) mod service;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use persistence::{configuration, insert_configuration};
