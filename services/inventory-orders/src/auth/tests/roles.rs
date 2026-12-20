//! Role and customer identity checks (L24).

use super::*;

/// Verifies that the provisioner role passes the role check and the customer role fails it.
#[test]
fn only_inventory_provisioner_role_is_accepted() {
    let authorized = AccessTokenClaims {
        realm_access: RealmAccess {
            roles: vec!["INVENTORY_PROVISIONER".to_owned()],
        },
        sub: None,
    };
    let customer = AccessTokenClaims {
        realm_access: RealmAccess {
            roles: vec!["CUSTOMER".to_owned()],
        },
        sub: None,
    };

    assert!(has_inventory_provisioner_role(&authorized));
    assert!(!has_inventory_provisioner_role(&customer));
}

#[tokio::test]
async fn rejects_a_missing_customer_role() {
    let (url, server) = serve_jwks(jwks(), StatusCode::OK).await;
    let verifier = verifier(url);
    let no_role = token(
        &["INVENTORY_PROVISIONER"],
        Some("customer-1"),
        Algorithm::RS256,
        Some("test-key"),
    );
    assert!(matches!(
        verifier.authenticate_customer(&bearer(&no_role)).await,
        Err(crate::auth::AuthError::Forbidden(_))
    ));
    server.stop().await;
}

#[tokio::test]
async fn rejects_a_blank_customer_subject() {
    let (url, server) = serve_jwks(jwks(), StatusCode::OK).await;
    let verifier = verifier(url);
    let empty_subject = token(
        &["CUSTOMER"],
        Some("  "),
        Algorithm::RS256,
        Some("test-key"),
    );
    assert!(matches!(
        verifier
            .authenticate_customer(&bearer(&empty_subject))
            .await,
        Err(crate::auth::AuthError::InvalidToken)
    ));
    server.stop().await;
}
