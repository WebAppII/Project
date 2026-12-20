use super::super::*;

#[test]
fn blank_origin_entries_produce_an_empty_allowlist() {
    let config = config(&[DATABASE, ("CORS_ALLOWED_ORIGINS", " , , ")]).unwrap();

    assert!(config.cors.allowed_origins.is_empty());
}

#[test]
fn empty_entries_are_removed() {
    let cfg = config(&[
        DATABASE,
        ("CORS_ALLOWED_ORIGINS", " , https://app.example.com ,, "),
    ])
    .unwrap();

    assert_eq!(cfg.cors.allowed_origins, ["https://app.example.com"]);
}

#[test]
fn local_port_is_accepted() {
    let cfg = config(&[DATABASE, ("CORS_ALLOWED_ORIGINS", "http://localhost:3000")]).unwrap();

    assert_eq!(cfg.cors.allowed_origins, ["http://localhost:3000"]);
}

#[test]
fn zero_max_age_is_accepted() {
    let cfg = config(&[DATABASE, ("CORS_MAX_AGE_SECONDS", "0")]).unwrap();

    assert_eq!(cfg.cors.max_age, Duration::from_secs(0));
}

#[test]
fn custom_max_age_is_accepted() {
    let cfg = config(&[DATABASE, ("CORS_MAX_AGE_SECONDS", "17")]).unwrap();

    assert_eq!(cfg.cors.max_age, Duration::from_secs(17));
}

#[test]
fn maximum_max_age_is_accepted() {
    let cfg = config(&[DATABASE, ("CORS_MAX_AGE_SECONDS", "86400")]).unwrap();

    assert_eq!(cfg.cors.max_age, Duration::from_secs(86400));
}

#[test]
fn wildcard_is_rejected() {
    let error = config(&[DATABASE, ("CORS_ALLOWED_ORIGINS", "*")]).unwrap_err();

    assert!(error.to_string().contains("CORS_ALLOWED_ORIGINS"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn missing_scheme_is_rejected() {
    let error = config(&[DATABASE, ("CORS_ALLOWED_ORIGINS", "app.example.com")]).unwrap_err();

    assert!(error.to_string().contains("CORS_ALLOWED_ORIGINS"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn empty_host_is_rejected() {
    let error = config(&[DATABASE, ("CORS_ALLOWED_ORIGINS", "https://")]).unwrap_err();

    assert!(error.to_string().contains("CORS_ALLOWED_ORIGINS"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn path_is_rejected() {
    let error = config(&[DATABASE, ("CORS_ALLOWED_ORIGINS", "https://a.com/")]).unwrap_err();

    assert!(error.to_string().contains("CORS_ALLOWED_ORIGINS"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn wildcard_host_is_rejected() {
    let error = config(&[DATABASE, ("CORS_ALLOWED_ORIGINS", "https://*.a.com")]).unwrap_err();

    assert!(error.to_string().contains("CORS_ALLOWED_ORIGINS"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn local_wildcard_is_rejected() {
    let error = config(&[DATABASE, ("CORS_ALLOWED_ORIGINS", "http://localhost:*")]).unwrap_err();

    assert!(error.to_string().contains("CORS_ALLOWED_ORIGINS"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn wildcard_port_is_rejected() {
    let error = config(&[DATABASE, ("CORS_ALLOWED_ORIGINS", "https://example.com:*")]).unwrap_err();

    assert!(error.to_string().contains("CORS_ALLOWED_ORIGINS"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn invalid_port_is_rejected() {
    let error = config(&[DATABASE, ("CORS_ALLOWED_ORIGINS", "http://localhost:abc")]).unwrap_err();

    assert!(error.to_string().contains("CORS_ALLOWED_ORIGINS"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn excessive_port_is_rejected() {
    let error =
        config(&[DATABASE, ("CORS_ALLOWED_ORIGINS", "http://localhost:99999")]).unwrap_err();

    assert!(error.to_string().contains("CORS_ALLOWED_ORIGINS"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn query_is_rejected() {
    let error = config(&[
        DATABASE,
        ("CORS_ALLOWED_ORIGINS", "https://example.com?x=1"),
    ])
    .unwrap_err();

    assert!(error.to_string().contains("CORS_ALLOWED_ORIGINS"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn credentials_is_rejected() {
    let error = config(&[
        DATABASE,
        ("CORS_ALLOWED_ORIGINS", "https://user:secret@example.com"),
    ])
    .unwrap_err();

    assert!(error.to_string().contains("CORS_ALLOWED_ORIGINS"));
    assert!(!error.to_string().contains("secret"));
}
