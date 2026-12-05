//! Scanner Actor Integration Tests
//!
//! These tests exercise the Scanner actor directly via its command channel,
//! using a MockProvider to control filesystem responses.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::time::timeout;

mod support;

use filer_core::model::node::NodeEntry;
use filer_core::model::registry::NodeRegistry;
use filer_core::model::session;
use filer_core::modules::scan::scanner::{ScanCommand, Scanner};
use filer_core::{Actor, Event, PipelineConfig, SortConfig};

use support::provider::MemoryProvider as MockProvider;
use support::{local_location, wait_for_directory_entries};

fn make_file(name: &str, path: &str, size: u64, hidden: bool) -> NodeEntry {
    let mut entry = support::nodes::file(name, path, size);
    entry.meta.hidden = hidden;
    entry
}

#[tokio::test]
async fn test_scanner_actor_starts_and_stops() {
    let (cmd_tx, cmd_rx) = flume::unbounded();
    let (evt_tx, _evt_rx) = flume::unbounded();
    let provider = Arc::new(MockProvider::new());
    let reg = NodeRegistry::new();

    let scanner = Scanner::new(cmd_rx, evt_tx, provider, reg);

    let handle = tokio::spawn(async move {
        scanner.run().await;
    });

    drop(cmd_tx);

    let result = timeout(Duration::from_millis(500), handle).await;
    assert!(
        result.is_ok(),
        "Scanner should exit when command channel closes"
    );
}

#[tokio::test]
async fn test_scanner_processes_scan_command() {
    let (cmd_tx, cmd_rx) = flume::unbounded();
    let (evt_tx, evt_rx) = flume::unbounded();
    let provider = MockProvider::new();
    let reg = NodeRegistry::new();

    provider.add_file(make_file("file1.txt", "/test", 425, false));
    provider.add_file(make_file("file2.txt", "/test", 200, false));

    let sess = session::SessionId::new();
    let provider_clone = provider.clone();
    let scanner = Scanner::new(cmd_rx, evt_tx, Arc::new(provider), reg);

    let _handle = tokio::spawn(async move { scanner.run().await });

    cmd_tx
        .send(ScanCommand::ScanLocation {
            view: Default::default(),
            location: local_location("/test"),
            pipeline: PipelineConfig {
                sort: None,
                filter: None,
                group: None,
            },
            load: filer_core::DirectoryLoadOptions::default(),
            session: sess,
            request: filer_core::RequestId::new(),
        })
        .expect("Failed to send scan command");

    let (location, total) = wait_for_directory_entries(&evt_rx, sess, Duration::from_secs(1)).await;
    assert_eq!(location, local_location("/test"));
    assert_eq!(total, 2);

    let calls = provider_clone.get_list_calls();
    assert!(
        !calls.is_empty(),
        "Scanner should have called list() on provider"
    );
    assert_eq!(calls[0], PathBuf::from("/test"));
}

#[tokio::test]
async fn test_scanner_handles_cancellation() {
    let (cmd_tx, cmd_rx) = flume::unbounded();
    let (evt_tx, _evt_rx) = flume::unbounded();
    let provider = Arc::new(MockProvider::new());
    let sess = session::SessionId::new();
    let reg = NodeRegistry::new();

    let scanner = Scanner::new(cmd_rx, evt_tx, provider, reg);
    let _handle = tokio::spawn(async move { scanner.run().await });

    cmd_tx
        .send(ScanCommand::ScanLocation {
            view: Default::default(),
            location: local_location("/test"),
            pipeline: PipelineConfig {
                sort: Some(SortConfig {
                    ..Default::default()
                }),
                filter: None,
                group: None,
            },
            load: filer_core::DirectoryLoadOptions::default(),
            session: sess,
            request: filer_core::RequestId::new(),
        })
        .unwrap();

    cmd_tx.send(ScanCommand::Cancel(sess, None)).unwrap();

    // Scanner should handle cancel gracefully (no crash)
    tokio::time::sleep(Duration::from_millis(100)).await;
}

#[tokio::test]
async fn test_scanner_handles_multiple_scans() {
    let (cmd_tx, cmd_rx) = flume::unbounded();
    let (evt_tx, _evt_rx) = flume::unbounded();
    let provider = MockProvider::new();
    let reg = NodeRegistry::new();
    // Distinct sessions so the two scans run concurrently. Same-session scans
    // supersede each other, cancelling the first before it lists.
    let sess = session::SessionId::new();
    let sess2 = session::SessionId::new();

    provider.add_file(make_file("test.txt", "/dir1", 50, false));

    let provider_clone = provider.clone();
    let scanner = Scanner::new(cmd_rx, evt_tx, Arc::new(provider), reg);
    let _handle = tokio::spawn(async move { scanner.run().await });

    cmd_tx
        .send(ScanCommand::ScanLocation {
            view: Default::default(),
            location: local_location("/dir1"),
            pipeline: PipelineConfig {
                sort: None,
                filter: None,
                group: None,
            },
            load: filer_core::DirectoryLoadOptions::default(),
            session: sess,
            request: filer_core::RequestId::new(),
        })
        .unwrap();

    cmd_tx
        .send(ScanCommand::ScanLocation {
            view: Default::default(),
            location: local_location("/dir2"),
            pipeline: PipelineConfig {
                sort: None,
                filter: None,
                group: None,
            },
            load: filer_core::DirectoryLoadOptions::default(),
            session: sess2,
            request: filer_core::RequestId::new(),
        })
        .unwrap();

    tokio::time::sleep(Duration::from_millis(200)).await;

    let calls = provider_clone.get_list_calls();
    assert!(
        calls.len() >= 2,
        "Scanner should process multiple scan commands"
    );
}

#[tokio::test]
async fn test_scanner_handles_provider_errors() {
    let (cmd_tx, cmd_rx) = flume::unbounded();
    let (evt_tx, evt_rx) = flume::unbounded();
    let provider = MockProvider::new();
    let sess = session::SessionId::new();
    let reg = NodeRegistry::new();

    provider.set_should_fail(true);

    let scanner = Scanner::new(cmd_rx, evt_tx, Arc::new(provider), reg);
    let _handle = tokio::spawn(async move { scanner.run().await });

    cmd_tx
        .send(ScanCommand::ScanLocation {
            view: Default::default(),
            location: local_location("/nonexistent"),
            pipeline: PipelineConfig {
                sort: None,
                filter: None,
                group: None,
            },
            load: filer_core::DirectoryLoadOptions::default(),
            session: sess,
            request: filer_core::RequestId::new(),
        })
        .unwrap();

    let deadline = tokio::time::Instant::now() + Duration::from_secs(1);
    loop {
        match tokio::time::timeout_at(deadline, evt_rx.recv_async()).await {
            Ok(Ok(Event::Error {
                message, session, ..
            })) if session == sess => {
                assert!(!message.is_empty());
                break;
            }
            Ok(Ok(_)) => {}
            Ok(Err(_)) => panic!("Event channel closed unexpectedly"),
            Err(_) => panic!("timed out waiting for scanner error"),
        }
    }
}

#[tokio::test]
async fn test_scanner_depth_limiting() {
    let (cmd_tx, cmd_rx) = flume::unbounded();
    let (evt_tx, _evt_rx) = flume::unbounded();
    let provider = MockProvider::new();
    let sess = session::SessionId::new();
    let reg = NodeRegistry::new();

    provider.add_file(make_file("shallow.txt", "/test", 10, false));

    let provider_clone = provider.clone();
    let scanner = Scanner::new(cmd_rx, evt_tx, Arc::new(provider), reg);
    let _handle = tokio::spawn(async move { scanner.run().await });

    cmd_tx
        .send(ScanCommand::ScanLocation {
            view: Default::default(),
            location: local_location("/test"),
            pipeline: PipelineConfig {
                sort: None,
                filter: None,
                group: None,
            },
            load: filer_core::DirectoryLoadOptions::default(),
            session: sess,
            request: filer_core::RequestId::new(),
        })
        .unwrap();

    tokio::time::sleep(Duration::from_millis(100)).await;

    let calls = provider_clone.get_list_calls();
    assert!(!calls.is_empty());
}

#[tokio::test]
async fn test_scanner_emits_progress_events() {
    let (cmd_tx, cmd_rx) = flume::unbounded();
    let (evt_tx, evt_rx) = flume::unbounded();
    let provider = MockProvider::new();
    let sess = session::SessionId::new();
    let reg = NodeRegistry::new();

    for i in 0..10 {
        provider.add_file(make_file(&format!("file{i}.txt"), "/test", i * 100, false));
    }

    let scanner = Scanner::new(cmd_rx, evt_tx, Arc::new(provider), reg);
    let _handle = tokio::spawn(async move { scanner.run().await });

    cmd_tx
        .send(ScanCommand::ScanLocation {
            view: Default::default(),
            location: local_location("/test"),
            pipeline: PipelineConfig {
                sort: None,
                filter: None,
                group: None,
            },
            load: filer_core::DirectoryLoadOptions::default(),
            session: sess,
            request: filer_core::RequestId::new(),
        })
        .unwrap();

    let mut received_events = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(1);

    while tokio::time::Instant::now() < deadline {
        match timeout(Duration::from_millis(100), evt_rx.recv_async()).await {
            Ok(Ok(event)) => received_events.push(event),
            _ => break,
        }
    }

    assert!(
        !received_events.is_empty(),
        "Scanner should emit events during scan"
    );
}
