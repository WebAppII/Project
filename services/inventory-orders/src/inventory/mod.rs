//! Session inventory provisioning and seat availability, grouped by feature (L06).

pub(crate) mod http;
pub(crate) mod ports;
pub(crate) mod service;

#[cfg(test)]
mod tests;
