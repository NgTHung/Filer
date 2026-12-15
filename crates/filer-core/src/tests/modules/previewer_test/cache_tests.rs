#[cfg(test)]
mod cache_tests {
    use super::*;

    #[tokio::test]
    async fn test_cache_hit_skips_generation() {
        let registry = NodeRegistry::new();
        let session = SessionId::new();
        let path = PathBuf::from("/tmp/cached.txt");

        let mock = MockPreviewProvider::instant(text_preview());
        let (cmd_tx, evt_rx, cache) = spawn_previewer(mock.clone(), registry);

        // Pre-populate cache
        cache.lock().unwrap().put(path.clone(), text_preview());

        cmd_tx
            .send(PreviewCommand::Generate {
                view: Default::default(),
                location: LocationRef::local(&path),
                options: None,
                event_mode: PreviewEventMode::Location,
                session,
                request: crate::model::request::RequestId::new(),
            })
            .unwrap();

        let event = wait_for_preview(&evt_rx, session).await;
        assert!(matches!(event, Event::PreviewReady { .. }));
        assert_eq!(
            mock.calls(),
            0,
            "Provider should not be called on cache hit"
        );
    }

    #[tokio::test]
    async fn test_cache_miss_calls_provider() {
        let registry = NodeRegistry::new();
        let session = SessionId::new();
        let path = PathBuf::from("/tmp/uncached.txt");

        let mock = MockPreviewProvider::instant(text_preview());
        let (cmd_tx, evt_rx, _cache) = spawn_previewer(mock.clone(), registry);

        cmd_tx
            .send(PreviewCommand::Generate {
                view: Default::default(),
                location: LocationRef::local(path),
                options: None,
                event_mode: PreviewEventMode::Location,
                session,
                request: crate::model::request::RequestId::new(),
            })
            .unwrap();

        let event = wait_for_preview(&evt_rx, session).await;
        assert!(matches!(event, Event::PreviewReady { .. }));
        assert_eq!(mock.calls(), 1);
    }

    #[tokio::test]
    async fn test_oversized_preview_reaches_caller_without_caching() {
        let (cmd_tx, cmd_rx) = flume::unbounded();
        let (evt_tx, evt_rx) = flume::unbounded();
        let mock = MockPreviewProvider::instant(text_preview());
        let mut preview_registry = PreviewRegistry::new();
        preview_registry.register(Box::new(mock.clone()));
        let cache = Arc::new(Mutex::new(PreviewCache::new(4, Duration::from_secs(60))));
        let previewer = Previewer::with_components(
            cmd_rx,
            evt_tx,
            Arc::new(NullProvider),
            NodeRegistry::new(),
            Arc::new(preview_registry),
            cache,
        );
        tokio::spawn(async move { previewer.run().await });

        let session = SessionId::new();
        let path = Path::new("/tmp/oversized.txt");
        for _ in 0..2 {
            cmd_tx
                .send(PreviewCommand::Generate {
                    view: Default::default(),
                    location: LocationRef::local(path),
                    options: None,
                    event_mode: PreviewEventMode::Location,
                    session,
                    request: RequestId::new(),
                })
                .unwrap();

            let event = wait_for_preview(&evt_rx, session).await;
            assert!(matches!(
                event,
                Event::PreviewReady { preview: PreviewData::Text { content, .. }, .. }
                    if content == "hello"
            ));
        }
        assert_eq!(mock.calls(), 2);
    }

    #[tokio::test]
    async fn test_location_preview_cache_hit_skips_provider() {
        let registry = NodeRegistry::new();
        let session = SessionId::new();
        let path = PathBuf::from("/tmp/location-cached.txt");

        let mock = MockPreviewProvider::instant(text_preview());
        let (cmd_tx, evt_rx, cache) = spawn_previewer(mock.clone(), registry);

        cache.lock().unwrap().put(path.clone(), text_preview());

        cmd_tx
            .send(PreviewCommand::Generate {
                view: Default::default(),
                location: LocationRef::local(&path),
                options: None,
                event_mode: PreviewEventMode::Location,
                session,
                request: RequestId::new(),
            })
            .unwrap();

        let event = wait_for_preview(&evt_rx, session).await;
        assert!(matches!(event, Event::PreviewReady { .. }));
        assert_eq!(
            mock.calls(),
            0,
            "Location preview should reuse direct-path cache entries"
        );
    }
}
