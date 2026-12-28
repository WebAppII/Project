use super::super::*;

#[tokio::test]
#[ignore = "requires Docker"]
async fn successful_cleanup_preserves_its_correlation_id() {
    // Arrange
    let (_container, db) = crate::test_support::database().await;
    let _guard = isolate_tracing();
    let (output, _logger) = capture();

    run_once(&db).await;

    // Act
    let records = events(&output);

    // Assert
    assert_eq!(records.len(), 2);
    assert_eq!(records[0]["fields"]["event"], "cleanup_started");
    assert_eq!(records[1]["fields"]["event"], "cleanup_completed");
    assert_eq!(records[1]["level"], "INFO");
    assert_eq!(run_id(&records[0]), run_id(&records[1]));
}
