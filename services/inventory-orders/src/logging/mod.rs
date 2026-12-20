//! Structured application logging and per-module log levels (L25).
//!
//! Request spans carry the correlation ID across related log events (L25).

use tracing::Subscriber;
use tracing_subscriber::{EnvFilter, filter::filter_fn, fmt::MakeWriter, layer::SubscriberExt};

// -----------------------------------------------------------------------------
// Output format
// -----------------------------------------------------------------------------

/// Human-readable logs for development and structured JSON logs
/// for production (L25).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LogFormat {
    Pretty,
    Json,
}

// -----------------------------------------------------------------------------
// Application targets and allowed fields
// -----------------------------------------------------------------------------

/// Accepts application events and spans only if every field name is allowed.
/// This filter cannot inspect values. Keep messages static and exclude
/// credentials, tokens, request bodies and raw errors from all fields (L25).
fn approved(meta: &tracing::Metadata<'_>) -> bool {
    (meta.target() == "inventory_orders" || meta.target().starts_with("inventory_orders::"))
        && meta.fields().iter().all(|field| {
            matches!(
                field.name(),
                "message"
                    | "event"
                    | "request_id"
                    | "method"
                    | "status"
                    | "elapsed_ms"
                    | "hold_id"
                    | "order_id"
                    | "error_kind"
                    | "port"
                    | "backtrace"
            )
        })
}

// -----------------------------------------------------------------------------
// Log levels
// -----------------------------------------------------------------------------

/// Parses a global log level and optional application module overrides (L25).
/// Rejects third-party targets and field matchers.
pub(crate) fn levels(spec: &str) -> Option<EnvFilter> {
    for directive in spec.split(',') {
        let level = match directive.split_once('=') {
            Some((target, level))
                if target == "inventory_orders"
                    || (target.starts_with("inventory_orders::")
                        && target.split("::").all(|part| {
                            !part.is_empty()
                                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                        })) =>
            {
                level
            }
            Some(_) => return None,
            None => directive,
        };

        if !matches!(level, "error" | "warn" | "info" | "debug" | "trace") {
            return None;
        }
    }

    // Keep correlation spans enabled for HTTP requests and background
    // tasks even when INFO events are filtered out (L25).
    let spec = format!("info,{spec},inventory_orders::context=info");
    EnvFilter::try_new(spec).ok()
}

// -----------------------------------------------------------------------------
// Subscriber configuration
// -----------------------------------------------------------------------------

/// Combines field and level filters with the selected output format.
/// Tests can supply an in-memory writer to inspect the emitted logs (L21).
pub(crate) fn subscriber<W>(
    format: LogFormat,
    filter: EnvFilter,
    writer: W,
) -> impl Subscriber + Send + Sync
where
    W: for<'a> MakeWriter<'a> + Send + Sync + 'static,
{
    let base = tracing_subscriber::registry()
        .with(filter_fn(approved))
        .with(filter);

    let layer = tracing_subscriber::fmt::layer().with_writer(writer);

    match format {
        LogFormat::Pretty => {
            Box::new(base.with(layer.pretty())) as Box<dyn Subscriber + Send + Sync>
        }
        LogFormat::Json => {
            // Preserve the request correlation ID across nested spans (L25).
            Box::new(base.with(layer.json().with_span_list(true)))
        }
    }
}

// -----------------------------------------------------------------------------
// Logging initialization and panic handling
// -----------------------------------------------------------------------------

/// Installs the global subscriber and prevents the default panic hook
/// from printing potentially sensitive panic payloads (L13, L25).
#[cfg(not(test))]
pub(crate) fn init(
    format: LogFormat,
    filter: EnvFilter,
) -> Result<(), tracing::subscriber::SetGlobalDefaultError> {
    tracing::subscriber::set_global_default(subscriber(format, filter, std::io::stdout))?;

    // The panic hook runs before CatchPanicLayer handles HTTP panics (L13).
    std::panic::set_hook(Box::new(|_| {
        if tracing::Span::current()
            .metadata()
            .is_some_and(|meta| meta.name() == "http_request")
        {
            // Leave reporting to the HTTP panic handler.
            return;
        }

        tracing::error!(
            event = "runtime_panic",
            backtrace = %std::backtrace::Backtrace::force_capture(),
            "Runtime panic"
        );
    }));

    Ok(())
}

// -----------------------------------------------------------------------------
// Tests
// -----------------------------------------------------------------------------

#[cfg(test)]
mod tests;
