//! Sales summary use cases tested without PostgreSQL (L15, L21).

use crate::domain::{Money, SessionId};
use crate::sales::ports::SalesReader;
use crate::sales::service::{SalesScope, SalesSummary, get_sales_summary};
use crate::service::ServiceError;
use chrono::Utc;

// -----------------------------------------------------------------------------
// Test double (L15, L21)
// -----------------------------------------------------------------------------

struct FakeSalesReader {
    expected_scope: SalesScope,
    result: Option<SalesSummary>,
}

impl SalesReader for FakeSalesReader {
    async fn sales_summary(
        &self,
        session: &SessionId,
        scope: &SalesScope,
    ) -> Result<Option<SalesSummary>, ServiceError> {
        assert_eq!(session.as_str(), "s1");
        assert_eq!(scope, &self.expected_scope);

        Ok(self.result.clone())
    }
}

fn summary() -> SalesSummary {
    SalesSummary {
        session_id: SessionId::new("s1").unwrap(),
        free_seats: 5,
        held_seats: 2,
        sold_seats: 3,
        gross_sales: Money::eur(3600),
        as_of: Utc::now(),
    }
}

// -----------------------------------------------------------------------------
// Sales summary retrieval
// -----------------------------------------------------------------------------

#[tokio::test]
async fn an_organiser_receives_the_visible_sales_summary() {
    // Arrange
    let session = SessionId::new("s1").unwrap();
    let scope = SalesScope::Organiser("organiser-1".to_owned());
    let expected = summary();

    let sales = FakeSalesReader {
        expected_scope: scope.clone(),
        result: Some(expected.clone()),
    };

    // Act
    let result = get_sales_summary(&sales, &session, &scope).await.unwrap();

    // Assert
    assert_eq!(result, Some(expected));
}

#[tokio::test]
async fn an_administrator_uses_the_unrestricted_scope() {
    // Arrange
    let session = SessionId::new("s1").unwrap();
    let scope = SalesScope::All;
    let expected = summary();

    let sales = FakeSalesReader {
        expected_scope: SalesScope::All,
        result: Some(expected.clone()),
    };

    // Act
    let result = get_sales_summary(&sales, &session, &scope).await.unwrap();

    // Assert
    assert_eq!(result, Some(expected));
}

#[tokio::test]
async fn a_missing_or_invisible_session_returns_none() {
    // Arrange
    let session = SessionId::new("s1").unwrap();
    let scope = SalesScope::Organiser("organiser-2".to_owned());

    let sales = FakeSalesReader {
        expected_scope: scope.clone(),
        result: None,
    };

    // Act
    let result = get_sales_summary(&sales, &session, &scope).await.unwrap();

    // Assert
    assert_eq!(result, None);
}
