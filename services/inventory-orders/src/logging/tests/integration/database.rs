use super::super::*;

#[test]
fn database_error_details_are_not_logged() {
    let out = capture(LogFormat::Json, "info", || {
        let _ =
            crate::error::Problem::from(crate::service::ServiceError::Database("secret-4".into()));
    });

    assert_eq!(parse_event(&out)["fields"]["event"], "database_failed");
    assert!(!out.contains("secret-4"));
}
