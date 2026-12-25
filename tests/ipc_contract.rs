use std::env;
use std::fs;
use std::path::Path;
use teamy_broker::broker::grants::ApprovalDuration;
use teamy_broker::broker::grants::GrantStore;
use teamy_broker::platform::pipe_security;
use teamy_broker::protocol::LEASE_MILLIS;
use teamy_broker::protocol::wire;
use tokio::task;
use tokio::task::JoinSet;
use tokio::time;
mod support;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use support::fake_adapter::FakeAdapter;
use support::fake_approval::FakeApproval;
use support::fake_storage::FakeStorage;
use support::request;
use teamy_broker::broker::engine::Engine;
use teamy_broker::broker::server::serve_at;
use teamy_broker::protocol::Backend;
use teamy_broker::protocol::CAPABILITIES;
use teamy_broker::protocol::Hello;
use teamy_broker::protocol::VERSION;
use teamy_broker::sdk::Client;
use teamy_cancellation::CancellationToken;
fn test_endpoint() -> String {
    format!(r"\\.\pipe\teamy-broker-test-{}", uuid::Uuid::new_v4())
}
#[tokio::test]
async fn real_windows_pipe_multiple_clients_purge_stop_and_single_instance() {
    let endpoint = test_endpoint();
    let approval = Arc::new(FakeApproval::default());
    let e = Arc::new(Engine::new(
        Arc::new(FakeAdapter::default()),
        Arc::<FakeApproval>::clone(&approval),
        Arc::new(FakeStorage::default()),
    ));
    let cancel = CancellationToken::new();
    let server = {
        let e = Arc::<Engine>::clone(&e);
        let cancel = cancel.clone();
        let endpoint = endpoint.clone();
        tokio::spawn(async move { serve_at(e, cancel, &endpoint, false).await })
    };
    let client = Client::new(None)
        .unwrap()
        .with_endpoint(endpoint.clone())
        .with_deadlines(Duration::from_secs(2), Duration::from_secs(3));
    while !client.status().await.unwrap().running {
        task::yield_now().await;
    }
    assert!(
        serve_at(e, CancellationToken::new(), &endpoint, false)
            .await
            .is_err()
    );
    let mut tasks = JoinSet::new();
    for _ in 0..8 {
        let client = client.clone();
        tasks.spawn(async move { client.acquire(request(Backend::Memory)).await.unwrap() });
    }
    let first = tasks.join_next().await.unwrap().unwrap();
    while let Some(next) = tasks.join_next().await {
        assert_eq!(first.lease_id, next.unwrap().lease_id);
    }
    assert_eq!(approval.calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        first.expose(<[u8]>::len).unwrap(),
        b"SYNTHETIC_SECRET_NEVER_LOG".len()
    );
    assert!(!format!("{first:?}").contains("SYNTHETIC"));
    assert_eq!(client.status().await.unwrap().active_leases, 1);
    client.purge(None).await.unwrap();
    assert_eq!(client.status().await.unwrap().active_leases, 0);
    client.stop_force().await.unwrap();
    server.await.unwrap().unwrap();
    assert!(!client.status().await.unwrap().running);
}
#[tokio::test]
async fn incompatible_peer_does_not_autostart_and_stalled_peer_times_out() {
    let endpoint = test_endpoint();
    let mut pipe = pipe_security::create(&endpoint, true).unwrap();
    let peer = tokio::spawn(async move {
        pipe.connect().await.unwrap();
        wire::write(
            &mut pipe,
            &Hello {
                version: VERSION + 1,
                capabilities: CAPABILITIES.iter().map(|c| (*c).into()).collect(),
                instance_id: String::new(),
            },
        )
        .await
        .unwrap();
        time::sleep(Duration::from_millis(100)).await;
    });
    let client = Client::new(Some("this-must-never-be-started.exe".into()))
        .unwrap()
        .with_endpoint(endpoint)
        .with_deadlines(Duration::from_millis(200), Duration::from_millis(300));
    let error = client.acquire(request(Backend::Memory)).await.unwrap_err();
    assert!(error.to_string().contains("incompatible"));
    peer.await.unwrap();
    let endpoint = test_endpoint();
    let pipe = pipe_security::create(&endpoint, true).unwrap();
    let peer = tokio::spawn(async move {
        pipe.connect().await.unwrap();
        time::sleep(Duration::from_millis(200)).await;
    });
    let client = Client::new(None)
        .unwrap()
        .with_endpoint(endpoint)
        .with_deadlines(Duration::from_millis(25), Duration::from_millis(100));
    let _ = client.acquire(request(Backend::Memory)).await.unwrap_err();
    peer.await.unwrap();
}
#[tokio::test]
async fn client_timeout_cancels_approval_and_prevents_adapter_read() {
    let endpoint = test_endpoint();
    let adapter = Arc::new(FakeAdapter::default());
    let approval = Arc::new(FakeApproval {
        delay: Duration::from_millis(150),
        ..Default::default()
    });
    let e = Arc::new(Engine::new(
        Arc::<FakeAdapter>::clone(&adapter),
        approval,
        Arc::new(FakeStorage::default()),
    ));
    let cancel = CancellationToken::new();
    let server = {
        let cancel = cancel.clone();
        let endpoint = endpoint.clone();
        tokio::spawn(async move { serve_at(e, cancel, &endpoint, false).await })
    };
    let client = Client::new(None)
        .unwrap()
        .with_endpoint(endpoint)
        .with_deadlines(Duration::from_secs(1), Duration::from_millis(50));
    while !client.status().await.unwrap().running {
        task::yield_now().await;
    }
    let _ = client.acquire(request(Backend::Memory)).await.unwrap_err();
    time::sleep(Duration::from_millis(200)).await;
    assert_eq!(adapter.calls.load(Ordering::SeqCst), 0);
    cancel.request_cancel("synthetic test complete");
    server.await.unwrap().unwrap();
}

#[tokio::test]
async fn sdk_autostart_race_has_one_ready_daemon_and_no_orphan_after_stop() {
    let endpoint = test_endpoint();
    let executable = Path::new(env!("CARGO_BIN_EXE_teamy-broker"))
        .parent()
        .unwrap()
        .join("examples")
        .join("synthetic_broker.exe");
    assert!(
        executable.is_file(),
        "build synthetic_broker example before running integration tests"
    );
    let client = Client::new(Some(executable))
        .unwrap()
        .with_endpoint(endpoint.clone())
        .with_start_arguments(vec![
            "--synthetic-test-only".into(),
            "--endpoint".into(),
            endpoint,
        ])
        .with_deadlines(Duration::from_secs(5), Duration::from_secs(10));
    let mut tasks = JoinSet::new();
    for _ in 0..8 {
        let client = client.clone();
        tasks.spawn(async move { client.acquire(request(Backend::Memory)).await.unwrap() });
    }
    let first = tasks.join_next().await.unwrap().unwrap();
    while let Some(result) = tasks.join_next().await {
        assert_eq!(first.lease_id, result.unwrap().lease_id);
    }
    client.stop_force().await.unwrap();
    for _ in 0..100 {
        if !client.status().await.unwrap().running {
            return;
        }
        time::sleep(Duration::from_millis(10)).await;
    }
    panic!("synthetic daemon did not stop");
}

#[tokio::test]
async fn ensure_running_starts_stopped_broker_reuses_live_instance_and_respects_disabled_mode() {
    let endpoint = test_endpoint();
    let disabled = Client::new(None)
        .unwrap()
        .with_endpoint(endpoint.clone())
        .with_deadlines(Duration::from_secs(2), Duration::from_secs(3));
    let err = disabled
        .ensure_running()
        .await
        .expect_err("disabled client must refuse autostart");
    assert!(err.to_string().contains("autostart not configured"));

    let executable = Path::new(env!("CARGO_BIN_EXE_teamy-broker"))
        .parent()
        .unwrap()
        .join("examples")
        .join("synthetic_broker.exe");
    assert!(
        executable.is_file(),
        "build synthetic_broker example before running integration tests"
    );
    let client = Client::new(Some(executable))
        .unwrap()
        .with_endpoint(endpoint.clone())
        .with_start_arguments(vec![
            "--synthetic-test-only".into(),
            "--endpoint".into(),
            endpoint,
        ])
        .with_deadlines(Duration::from_secs(5), Duration::from_secs(10));

    let started = client.ensure_running().await.unwrap();
    assert!(started.running);
    // Reusing an already-running broker succeeds even on a non-autostart client.
    let reused = disabled.ensure_running().await.unwrap();
    assert!(reused.running);

    client.stop_force().await.unwrap();
    for _ in 0..100 {
        if !client.status().await.unwrap().running {
            return;
        }
        time::sleep(Duration::from_millis(10)).await;
    }
    panic!("synthetic daemon did not stop");
}

async fn start_grants_server(
    store_path: &Path,
    duration: ApprovalDuration,
) -> (
    Client,
    Arc<FakeAdapter>,
    Arc<FakeApproval>,
    task::JoinHandle<eyre::Result<()>>,
) {
    let endpoint = test_endpoint();
    let adapter = Arc::new(FakeAdapter::default());
    let approval = Arc::new(FakeApproval {
        duration,
        ..Default::default()
    });
    let engine = Arc::new(
        Engine::new(
            Arc::<FakeAdapter>::clone(&adapter),
            Arc::<FakeApproval>::clone(&approval),
            Arc::new(FakeStorage::default()),
        )
        .with_grant_store(Arc::new(
            GrantStore::at_path(store_path.to_path_buf()).unwrap(),
        )),
    );
    let server = {
        let endpoint = endpoint.clone();
        tokio::spawn(
            async move { serve_at(engine, CancellationToken::new(), &endpoint, false).await },
        )
    };
    let client = Client::new(None)
        .unwrap()
        .with_endpoint(endpoint)
        .with_deadlines(Duration::from_secs(2), Duration::from_secs(3));
    while !client.status().await.unwrap().running {
        task::yield_now().await;
    }
    (client, adapter, approval, server)
}

#[tokio::test]
async fn real_windows_pipe_variable_lease_remembered_grants_list_revoke_and_restart_survival() {
    let temp_dir =
        env::temp_dir().join(format!("teamy-broker-ipc-grants-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&temp_dir).unwrap();
    let store_path = temp_dir.join("grants-v1.dpapi");

    let (client, _adapter, _approval, server) =
        start_grants_server(&store_path, ApprovalDuration::FourHours).await;

    let req = request(Backend::Memory);
    let secret = client.acquire(req.clone()).await.unwrap();
    let now = wire::unix_ms().unwrap();
    assert!(secret.expires_unix_ms() > now + LEASE_MILLIS);
    assert_eq!(
        secret.expose(<[u8]>::len).unwrap(),
        b"SYNTHETIC_SECRET_NEVER_LOG".len()
    );

    let status = client.status().await.unwrap();
    assert_eq!(status.active_leases, 1);
    assert_eq!(status.active_remembered_grants, 1);
    let status_json = facet_json::to_string(&status).unwrap();
    assert!(!status_json.contains("op://Synthetic"));
    assert!(!status_json.contains("example.invalid"));

    let listed = client.list_remembered_grants().await.unwrap();
    assert_eq!(listed.grants.len(), 1);
    let summary = &listed.grants[0];
    assert_eq!(summary.account, req.account);
    assert_eq!(summary.secret_ref, req.secret_ref);
    assert_eq!(summary.requesting_app, req.requesting_app);
    assert_eq!(summary.destination, req.destination);
    assert!(summary.remaining_secs > 3 * 60 * 60);
    assert!(
        !facet_json::to_string(&listed)
            .unwrap()
            .contains("SYNTHETIC_SECRET")
    );

    let detail = client
        .show_remembered_grant(summary.id.to_uppercase())
        .await
        .unwrap();
    assert_eq!(detail.id, summary.id);
    assert_eq!(detail.account, req.account);
    assert_eq!(detail.secret_ref, req.secret_ref);
    assert_eq!(detail.requesting_app, req.requesting_app);
    assert_eq!(detail.destination, req.destination);
    assert_eq!(detail.purpose, req.purpose);
    assert_eq!(detail.backend, Backend::Memory);
    assert_eq!(detail.lease_duration_millis, 4 * 60 * 60 * 1_000);
    assert_eq!(detail.created_unix_ms, summary.created_unix_ms);
    assert_eq!(detail.expires_unix_ms, summary.expires_unix_ms);
    assert!(detail.remaining_secs > 3 * 60 * 60);
    assert!(
        !facet_json::to_string(&detail)
            .unwrap()
            .contains("SYNTHETIC_SECRET")
    );
    let missing_err = client
        .show_remembered_grant(uuid::Uuid::new_v4().to_string())
        .await
        .unwrap_err();
    assert!(missing_err.to_string().contains("not found"));

    client.stop_force().await.unwrap();
    server.await.unwrap().unwrap();

    // Restart with a fresh Engine reloading the DPAPI store: cached secret is wiped, grant survives.
    let (client2, restarted_adapter, restarted_approval, server2) =
        start_grants_server(&store_path, ApprovalDuration::Once15m).await;
    let status_after_restart = client2.status().await.unwrap();
    assert_eq!(status_after_restart.active_leases, 0);
    assert_eq!(status_after_restart.active_remembered_grants, 1);

    let reacquired = client2.acquire(req.clone()).await.unwrap();
    assert_eq!(restarted_approval.calls.load(Ordering::SeqCst), 0);
    assert_eq!(restarted_adapter.calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        reacquired.expose(<[u8]>::len).unwrap(),
        b"SYNTHETIC_SECRET_NEVER_LOG".len()
    );

    // Revoke by exact ID over IPC and verify subsequent acquire re-prompts.
    let revoke_one = client2
        .revoke_remembered_grants(Some(summary.id.clone()))
        .await
        .unwrap();
    assert_eq!(revoke_one.revoked_count, 1);
    assert_eq!(
        client2.list_remembered_grants().await.unwrap().grants.len(),
        0
    );
    assert_eq!(client2.status().await.unwrap().active_remembered_grants, 0);
    assert_eq!(client2.status().await.unwrap().active_leases, 0);

    let _ = client2.acquire(req).await.unwrap();
    assert_eq!(restarted_approval.calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        client2
            .revoke_remembered_grants(None)
            .await
            .unwrap()
            .revoked_count,
        0
    );

    client2.stop_force().await.unwrap();
    server2.await.unwrap().unwrap();
    let _ = fs::remove_dir_all(&temp_dir);
}
