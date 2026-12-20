//! Role and customer identity checks (L24).

use super::super::*;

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
