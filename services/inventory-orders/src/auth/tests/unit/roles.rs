//! Role and customer identity checks (L24).

use super::super::*;
use crate::auth::middleware::is_ticketing_service;

/// Verifies that the provisioner role passes the role check and the customer role fails it.
#[test]
fn only_inventory_provisioner_role_is_accepted() {
    // Arrange
    let authorized = AccessTokenClaims {
        realm_access: RealmAccess {
            roles: vec!["INVENTORY_PROVISIONER".to_owned()],
        },
        sub: None,
        azp: None,
    };

    // Act
    let customer = AccessTokenClaims {
        realm_access: RealmAccess {
            roles: vec!["CUSTOMER".to_owned()],
        },
        sub: None,
        azp: None,
    };

    // Assert
    assert!(has_inventory_provisioner_role(&authorized));
    assert!(!has_inventory_provisioner_role(&customer));
}

// -----------------------------------------------------------------------------
// Ticketing service authorisation (L23, L24)
// -----------------------------------------------------------------------------

/// Builds verified claims for service authorisation tests.
fn ticketing_claims(client: Option<&str>, roles: &[&str]) -> AccessTokenClaims {
    AccessTokenClaims {
        realm_access: RealmAccess {
            roles: roles.iter().map(|role| (*role).to_owned()).collect(),
        },
        sub: Some("service-account-id".to_owned()),
        azp: client.map(str::to_owned),
    }
}

#[test]
fn ticketing_with_the_required_role_is_authorised() {
    // Arrange
    let claims = ticketing_claims(Some("ticketing-service"), &["TICKET_CONTEXT_READER"]);

    // Act
    let actual = is_ticketing_service(&claims);

    // Assert
    assert!(actual);
}

#[test]
fn ticketing_without_the_required_role_is_rejected() {
    // Arrange
    let claims = ticketing_claims(Some("ticketing-service"), &[]);

    // Act
    let actual = is_ticketing_service(&claims);

    // Assert
    assert!(!actual);
}

#[test]
fn another_service_with_the_ticketing_role_is_rejected() {
    // Arrange
    let claims = ticketing_claims(Some("catalogue-service"), &["TICKET_CONTEXT_READER"]);

    // Act
    let actual = is_ticketing_service(&claims);

    // Assert
    assert!(!actual);
}

#[test]
fn a_missing_authorised_party_is_rejected() {
    // Arrange
    let claims = ticketing_claims(None, &["TICKET_CONTEXT_READER"]);

    // Act
    let actual = is_ticketing_service(&claims);

    // Assert
    assert!(!actual);
}

#[test]
fn user_roles_do_not_grant_ticketing_access() {
    // Arrange (inline inputs or shared fixtures)

    for role in ["CUSTOMER", "ORGANIZER", "ADMIN"] {
        let claims = ticketing_claims(Some("ticketing-service"), &[role]);

        // Act
        let actual = is_ticketing_service(&claims);

        // Assert
        assert!(!actual);
    }
}
