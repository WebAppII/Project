//! Verify correlation across independent runs without waiting for the hourly timer (L21, L22).

use super::run_once;
use std::sync::{Arc, Mutex};
use tracing::instrument::WithSubscriber;

#[derive(Clone, Default)]
struct LogBuffer(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for LogBuffer {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn each_run_has_its_own_id_even_when_the_database_is_unavailable() {
    let (_container, db) = crate::test_support::database().await;
    let logs = LogBuffer::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .without_time()
        .with_writer(move || writer.clone())
        .finish();

    async {
        run_once(&db).await;
        db.close().await;
        run_once(&db).await;
    }
    .with_subscriber(subscriber)
    .await;

    let output = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    let ids: Vec<_> = output
        .lines()
        .filter(|line| line.contains("Cleanup started"))
        .map(|line| {
            let (_, tail) = line.split_once("request_id=cleanup-").unwrap();
            let id = tail
                .chars()
                .take_while(char::is_ascii_hexdigit)
                .collect::<String>();
            assert_eq!(id.len(), 32);
            id
        })
        .collect();
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1]);
    assert!(
        output
            .lines()
            .any(|line| line.contains(&ids[0]) && line.contains("Cleanup completed"))
    );
    assert!(output.lines().any(|line| line.contains(&ids[1])
        && line.contains("pool_closed")
        && line.contains("Could not purge")));
}
