//! Seat reservation and hold lookup, organised by feature (L06).

mod dto;
pub(crate) mod http;
pub(crate) mod leases;
mod ports;
mod service;
mod store;
mod validation;

#[cfg(test)]
mod tests;

// Expose only the helpers needed by tests outside this feature.
#[cfg(test)]
pub(crate) use self::store::find_hold;
#[cfg(test)]
pub(crate) use service::place_hold;
