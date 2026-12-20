//! Order creation from holds and order lookup, organised by feature (L06).

pub(crate) mod http;
mod ports;
mod service;
mod store;

#[cfg(test)]
mod tests;

// Expose only the helpers needed by tests outside this feature.
#[cfg(test)]
pub(crate) use self::store::find_order;
#[cfg(test)]
pub(crate) use service::create_order;
