use crate::error::{Problem, panic_to_problem};
use axum::http::StatusCode;

#[test]
fn panic_payload_types_map_to_internal_error() {
    // Arrange (inline inputs or shared fixtures)

    for panic in [
        Box::new("string panic") as Box<dyn std::any::Any + Send>,
        Box::new(String::from("owned panic")),
        Box::new(17_u8),
    ] {
        // Act
        let response = panic_to_problem(panic);

        // Assert
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(
            response.extensions().get::<Problem>().unwrap().class.code,
            "internal_error"
        );
    }
}
