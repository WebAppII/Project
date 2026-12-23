//! HTTP handler for session sales summaries (L10, L12, L24).

use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::{Path, State},
    http::header,
    response::{IntoResponse, Response},
};

use super::service::{SalesScope, get_sales_summary};
use crate::domain::SessionId;
use crate::error::{self, Problem, Result};
use crate::state::App;

// -----------------------------------------------------------------------------
// GET /organiser/sessions/{sessionId}/sales-summary
// -----------------------------------------------------------------------------

/// Returns the sales summary to the session organiser or an administrator (L24).
///
/// Missing sessions and sessions belonging to another organiser
/// produce the same 404 response.
pub(crate) async fn summary(
    State(app): State<Arc<App>>,
    Extension(scope): Extension<SalesScope>,
    Path(session): Path<String>,
) -> Result<Response> {
    let session = SessionId::new(session)
        .ok_or_else(|| Problem::new(&error::INVALID_PARAMETER, "Session ID must not be empty"))?;

    let summary = get_sales_summary(&app.db, &session, &scope)
        .await?
        .ok_or_else(|| Problem::new(&error::INVENTORY_NOT_FOUND, "Session inventory not found"))?;

    Ok(([(header::CACHE_CONTROL, "no-store")], Json(summary)).into_response())
}
