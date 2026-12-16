//! Structured application events and per-target levels (L25, slides 7-11).
use tracing::Subscriber;
use tracing_subscriber::{EnvFilter, filter::filter_fn, fmt::MakeWriter, layer::SubscriberExt};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LogFormat {
    Pretty,
    Json,
}

/// Restrict output to application metadata and approved fields (L25, slide 9).
/// Messages must be static. Do not interpolate a body, a token or a raw error.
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

/// Accept per-module levels, not arbitrary field matchers or third-party targets.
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
    // Correlation spans must survive even when INFO events are filtered out.
    let spec = format!("info,{spec},inventory_orders::context=info");
    EnvFilter::try_new(spec).ok()
}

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
        LogFormat::Json => Box::new(base.with(layer.json().with_span_list(false))),
    }
}

#[cfg(not(test))]
pub(crate) fn init(
    format: LogFormat,
    filter: EnvFilter,
) -> Result<(), tracing::subscriber::SetGlobalDefaultError> {
    tracing::subscriber::set_global_default(subscriber(format, filter, std::io::stdout))?;
    // The default panic hook prints the payload before CatchPanicLayer can redact it.
    std::panic::set_hook(Box::new(|_| {
        if tracing::Span::current()
            .metadata()
            .is_some_and(|meta| meta.name() == "http_request")
        {
            return; // The HTTP boundary reports the failure once (L13).
        }
        tracing::error!(event = "runtime_panic", backtrace = %std::backtrace::Backtrace::force_capture(), "Runtime panic");
    }));
    Ok(())
}

#[cfg(test)]
mod tests;
