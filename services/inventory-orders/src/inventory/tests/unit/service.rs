//! Provisioning outcomes with a stub for the inventory port (L15, L21).

use super::{parse, valid_configuration};
use crate::domain::SessionId;
use crate::inventory::{
    SessionInventory,
    ports::InventoryStore,
    service::{ProvisioningOutcome, provision_inventory},
    validation::ValidatedInventory,
};
use crate::service::ServiceError;

/// Returns the insert and lookup results selected by each test (L21).
struct InventoryStub {
    inserted: bool,
    existing: Option<SessionInventory>,
}

impl InventoryStore for InventoryStub {
    async fn configuration(
        &self,
        _session: &SessionId,
    ) -> Result<Option<SessionInventory>, ServiceError> {
        Ok(self.existing.clone())
    }

    async fn insert_configuration(
        &self,
        _session: &SessionId,
        _configuration: &SessionInventory,
    ) -> Result<bool, ServiceError> {
        Ok(self.inserted)
    }
}

async fn provision(store: InventoryStub) -> Result<ProvisioningOutcome, ServiceError> {
    let input = ValidatedInventory::try_from(parse(valid_configuration())).unwrap();
    let session = SessionId::new("session-1").unwrap();
    provision_inventory(&store, &session, &input).await
}

#[tokio::test]
async fn creates_new_inventory_and_returns_its_version() {
    // Arrange
    let store = InventoryStub {
        inserted: true,
        existing: None,
    };

    // Act
    let result = provision(store).await;

    // Assert
    assert!(matches!(result, Ok(ProvisioningOutcome::Created(1))));
}

#[tokio::test]
async fn an_identical_retry_returns_the_unchanged_version() {
    // Arrange
    let store = InventoryStub {
        inserted: false,
        existing: Some(parse(valid_configuration())),
    };

    // Act
    let result = provision(store).await;

    // Assert
    assert!(matches!(result, Ok(ProvisioningOutcome::Unchanged(1))));
}

#[tokio::test]
async fn a_different_configuration_with_the_same_version_conflicts() {
    // Arrange
    let mut existing = valid_configuration();
    existing["seats"][0]["number"] = "2".into();
    let store = InventoryStub {
        inserted: false,
        existing: Some(parse(existing)),
    };

    // Act
    let result = provision(store).await;

    // Assert
    assert!(matches!(result, Ok(ProvisioningOutcome::Conflict)));
}

#[tokio::test]
async fn provisioning_reports_missing_inventory_when_the_existing_row_is_absent() {
    // Arrange
    let store = InventoryStub {
        inserted: false,
        existing: None,
    };

    // Act
    let result = provision(store).await;

    // Assert
    assert!(matches!(result, Err(ServiceError::InventoryNotFound)));
}
