use std::env;
use std::fs;
use tokio::task;
use tokio::task::JoinSet;
use tokio::time;
mod support;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;
use support::fake_adapter::FakeAdapter;
use support::fake_approval::FakeApproval;
use support::fake_storage::FakeStorage;
use support::request;
use teamy_broker::broker::engine::Engine;
use teamy_broker::broker::grants::ApprovalDuration;
use teamy_broker::broker::grants::GrantStore;
use teamy_broker::broker::grants::RememberedGrant;
use teamy_broker::broker::lease::Lease;
use teamy_broker::protocol::Backend;
use teamy_broker::protocol::Hello;
use teamy_broker::protocol::LEASE_MILLIS;
use teamy_broker::protocol::MAX_LEASE_MILLIS;
use teamy_broker::protocol::Request;
use teamy_broker::protocol::{self};
use teamy_broker::sdk::resolve_provider;
fn engine(
    adapter: Arc<FakeAdapter>,
    approval: Arc<FakeApproval>,
    storage: Arc<FakeStorage>,
) -> Arc<Engine> {
    Arc::new(Engine::new(adapter, approval, storage))
}
#[tokio::test]
async fn multiple_clients_share_only_exact_approved_use_and_fixed_deadline() {
    let adapter = Arc::new(FakeAdapter::default());
    let approval = Arc::new(FakeApproval::default());
    let storage = Arc::new(FakeStorage::default());
    let e = engine(Arc::clone(&adapter), Arc::clone(&approval), storage);
    let mut clients = JoinSet::new();
    for _ in 0..12 {
        let e = Arc::clone(&e);
        clients.spawn(async move {
            e.acquire(
                request(Backend::Memory),
                1,
                Arc::new(AtomicBool::new(false)),
            )
            .await
            .unwrap()
        });
    }
    let first = clients.join_next().await.unwrap().unwrap();
    while let Some(result) = clients.join_next().await {
        let next = result.unwrap();
        assert_eq!(next.id, first.id);
        assert_eq!(next.expires, first.expires);
    }
    assert_eq!(adapter.calls.load(Ordering::SeqCst), 1);
    assert_eq!(approval.calls.load(Ordering::SeqCst), 1);
    let mut changed = request(Backend::Memory);
    changed.destination = "https://other.example.invalid".into();
    let other = e
        .acquire(changed, 2, Arc::new(AtomicBool::new(false)))
        .await
        .unwrap();
    assert_ne!(first.id, other.id);
    assert_eq!(approval.calls.load(Ordering::SeqCst), 2);
    e.purge(Some(&first.id)).await.unwrap();
    assert_eq!(e.status().await.unwrap().active_leases, 1);
    e.purge(None).await.unwrap();
    assert_eq!(e.status().await.unwrap().active_leases, 0);
}
#[tokio::test]
async fn denied_approval_never_reads_and_adapter_denial_never_publishes() {
    let a = Arc::new(FakeAdapter::default());
    let s = Arc::new(FakeStorage::default());
    let e = engine(
        Arc::clone(&a),
        Arc::new(FakeApproval {
            denied: true,
            ..Default::default()
        }),
        Arc::clone(&s),
    );
    let _ = e
        .acquire(
            request(Backend::Memory),
            1,
            Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap_err();
    assert_eq!(a.calls.load(Ordering::SeqCst), 0);
    assert!(s.published.lock().unwrap().is_empty());
    let e = engine(
        Arc::new(FakeAdapter {
            fail: true,
            ..Default::default()
        }),
        Arc::new(FakeApproval::default()),
        Arc::clone(&s),
    );
    let _ = e
        .acquire(
            request(Backend::Memory),
            1,
            Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap_err();
    assert!(s.published.lock().unwrap().is_empty());
}
#[tokio::test]
async fn registration_failure_never_grants_and_cleanup_failure_removes_visible_lease() {
    let s = Arc::new(FakeStorage::default());
    s.fail_publish.store(true, Ordering::SeqCst);
    let e = engine(
        Arc::new(FakeAdapter::default()),
        Arc::new(FakeApproval::default()),
        Arc::clone(&s),
    );
    let _ = e
        .acquire(
            request(Backend::Memory),
            1,
            Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap_err();
    assert_eq!(e.status().await.unwrap().active_leases, 0);
    s.fail_publish.store(false, Ordering::SeqCst);
    let granted = e
        .acquire(
            request(Backend::Memory),
            1,
            Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap();
    s.fail_remove.store(true, Ordering::SeqCst);
    let _ = e.purge(Some(&granted.id)).await;
    let status = e.status().await.unwrap();
    assert_eq!(status.active_leases, 0);
    assert!(status.cleanup_failures > 0);
    s.fail_remove.store(false, Ordering::SeqCst);
    e.purge(None).await.unwrap();
}
#[tokio::test]
async fn purge_during_approval_cancels_publication() {
    let a = Arc::new(FakeAdapter::default());
    let approval = Arc::new(FakeApproval {
        delay: Duration::from_millis(100),
        ..Default::default()
    });
    let s = Arc::new(FakeStorage::default());
    let e = engine(Arc::clone(&a), Arc::clone(&approval), Arc::clone(&s));
    let task = {
        let e = Arc::clone(&e);
        tokio::spawn(async move {
            e.acquire(
                request(Backend::Memory),
                1,
                Arc::new(AtomicBool::new(false)),
            )
            .await
        })
    };
    while approval.calls.load(Ordering::SeqCst) == 0 {
        task::yield_now().await;
    }
    e.purge(None).await.unwrap();
    let _ = task.await.unwrap().unwrap_err();
    assert!(s.published.lock().unwrap().is_empty());
    assert_eq!(a.calls.load(Ordering::SeqCst), 0);
}
#[tokio::test]
async fn all_explicit_backends_obey_same_approval_and_purge_contract() {
    for backend in [
        Backend::Memory,
        Backend::WindowsCredentialManager("teamy-broker/synthetic-test".into()),
        Backend::WellKnownFile(
            env::temp_dir()
                .join("teamy-broker-synthetic-test.bin")
                .to_string_lossy()
                .into_owned(),
        ),
    ] {
        let s = Arc::new(FakeStorage::default());
        let e = engine(
            Arc::new(FakeAdapter::default()),
            Arc::new(FakeApproval::default()),
            Arc::clone(&s),
        );
        let lease = e
            .acquire(request(backend), 1, Arc::new(AtomicBool::new(false)))
            .await
            .unwrap();
        assert_eq!(s.published.lock().unwrap().len(), 1);
        e.purge(Some(&lease.id)).await.unwrap();
        assert_eq!(s.removals.load(Ordering::SeqCst), 1);
    }
}
#[test]
fn lease_duration_bounds_and_boundary_reject_even_before_cleanup() {
    let now = protocol::wire::unix_ms().unwrap();
    let mut lease = Lease::new(
        request(Backend::Memory),
        zeroize::Zeroizing::new(b"synthetic".to_vec()),
        now,
        Instant::now(),
        Duration::from_millis(LEASE_MILLIS),
    )
    .unwrap();
    assert_eq!(lease.expires - now, LEASE_MILLIS);
    assert!(lease.valid(lease.expires - 1));
    assert!(!lease.valid(lease.expires));
    lease.deadline = Instant::now().checked_sub(Duration::from_secs(1)).unwrap();
    assert!(!lease.valid(now));

    let four_hours = Duration::from_hours(4);
    let extended = Lease::new(
        request(Backend::Memory),
        zeroize::Zeroizing::new(b"synthetic".to_vec()),
        now,
        Instant::now(),
        four_hours,
    )
    .unwrap();
    assert_eq!(extended.expires - now, 4 * 60 * 60 * 1_000);

    let _ = Lease::new(
        request(Backend::Memory),
        zeroize::Zeroizing::new(b"synthetic".to_vec()),
        now,
        Instant::now(),
        Duration::ZERO,
    )
    .unwrap_err();
    let _ = Lease::new(
        request(Backend::Memory),
        zeroize::Zeroizing::new(b"synthetic".to_vec()),
        now,
        Instant::now(),
        Duration::from_millis(MAX_LEASE_MILLIS + 1),
    )
    .unwrap_err();
}

#[tokio::test]
async fn remembered_grant_skips_second_prompt_and_persists_across_restart() {
    let temp_dir = env::temp_dir().join(format!(
        "teamy-broker-restart-grants-{}",
        uuid::Uuid::new_v4()
    ));
    fs::create_dir_all(&temp_dir).unwrap();
    let store_path = temp_dir.join("grants-v1.dpapi");

    let adapter = Arc::new(FakeAdapter::default());
    let approval = Arc::new(FakeApproval {
        duration: ApprovalDuration::SevenDays,
        ..Default::default()
    });
    let store = Arc::new(GrantStore::at_path(store_path.clone()).unwrap());
    let first_engine = Engine::new(
        Arc::<FakeAdapter>::clone(&adapter),
        Arc::<FakeApproval>::clone(&approval),
        Arc::new(FakeStorage::default()),
    )
    .with_grant_store(store);

    let req = request(Backend::Memory);
    let first_grant = first_engine
        .acquire(req.clone(), 1, Arc::new(AtomicBool::new(false)))
        .await
        .unwrap();
    let now = protocol::wire::unix_ms().unwrap();
    // Seven-day remembered consent caps active lease at MAX_LEASE_MILLIS (24 hours).
    assert!(first_grant.expires > now + LEASE_MILLIS);
    assert!(first_grant.expires <= now + MAX_LEASE_MILLIS + 1_000);
    assert_eq!(approval.calls.load(Ordering::SeqCst), 1);
    assert_eq!(adapter.calls.load(Ordering::SeqCst), 1);
    let status = first_engine.status().await.unwrap();
    assert_eq!(status.active_leases, 1);
    assert_eq!(status.active_remembered_grants, 1);

    // Purging active cached leases preserves the Layer 1 remembered grant; re-acquiring skips the prompt.
    first_engine.purge(None).await.unwrap();
    assert_eq!(first_engine.status().await.unwrap().active_leases, 0);
    assert_eq!(
        first_engine
            .status()
            .await
            .unwrap()
            .active_remembered_grants,
        1
    );
    let second_grant = first_engine
        .acquire(req.clone(), 2, Arc::new(AtomicBool::new(false)))
        .await
        .unwrap();
    assert_ne!(second_grant.id, first_grant.id);
    assert_eq!(approval.calls.load(Ordering::SeqCst), 1);
    assert_eq!(adapter.calls.load(Ordering::SeqCst), 2);

    // Different scope must still prompt.
    let mut other_scope = req.clone();
    other_scope.destination = "https://other.example.invalid".into();
    let _ = first_engine
        .acquire(other_scope, 3, Arc::new(AtomicBool::new(false)))
        .await
        .unwrap();
    assert_eq!(approval.calls.load(Ordering::SeqCst), 2);
    drop(first_engine);

    // Simulated broker restart: fresh Engine with reloaded DPAPI GrantStore has 0 active leases
    // (cached secrets wiped on restart) but retains remembered consent and skips prompt.
    let restarted_adapter = Arc::new(FakeAdapter::default());
    let restarted_approval = Arc::new(FakeApproval {
        duration: ApprovalDuration::Once15m,
        ..Default::default()
    });
    let restarted_engine = Engine::new(
        Arc::<FakeAdapter>::clone(&restarted_adapter),
        Arc::<FakeApproval>::clone(&restarted_approval),
        Arc::new(FakeStorage::default()),
    )
    .with_grant_store(Arc::new(GrantStore::at_path(store_path).unwrap()));
    let restarted_status = restarted_engine.status().await.unwrap();
    assert_eq!(restarted_status.active_leases, 0);
    assert_eq!(restarted_status.active_remembered_grants, 2);
    assert!(restarted_status.safe_to_stop);

    let _ = restarted_engine
        .acquire(req, 4, Arc::new(AtomicBool::new(false)))
        .await
        .unwrap();
    assert_eq!(restarted_approval.calls.load(Ordering::SeqCst), 0);
    assert_eq!(restarted_adapter.calls.load(Ordering::SeqCst), 1);
    let _ = fs::remove_dir_all(&temp_dir);
}

#[tokio::test]
async fn revoking_or_expiring_remembered_grant_retires_active_lease_and_reprompts() {
    let temp_dir = env::temp_dir().join(format!(
        "teamy-broker-revoke-expire-{}",
        uuid::Uuid::new_v4()
    ));
    fs::create_dir_all(&temp_dir).unwrap();
    let req = request(Backend::Memory);

    let approval = Arc::new(FakeApproval {
        duration: ApprovalDuration::FourHours,
        ..Default::default()
    });
    let engine = Engine::new(
        Arc::new(FakeAdapter::default()),
        Arc::<FakeApproval>::clone(&approval),
        Arc::new(FakeStorage::default()),
    )
    .with_grant_store(Arc::new(
        GrantStore::at_path(temp_dir.join("grants-v1.dpapi")).unwrap(),
    ));
    let granted = engine
        .acquire(req.clone(), 1, Arc::new(AtomicBool::new(false)))
        .await
        .unwrap();
    assert_eq!(approval.calls.load(Ordering::SeqCst), 1);

    let listed = engine.list_remembered_grants().await.unwrap();
    assert_eq!(listed.grants.len(), 1);
    let detail = engine
        .show_remembered_grant(listed.grants[0].id.to_uppercase())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(detail.id, listed.grants[0].id);
    assert_eq!(detail.backend, Backend::Memory);
    assert_eq!(detail.lease_duration_millis, 4 * 60 * 60 * 1_000);
    assert!(
        engine
            .show_remembered_grant(uuid::Uuid::new_v4().to_string())
            .await
            .unwrap()
            .is_none()
    );
    let revoked = engine
        .revoke_remembered_grants(Some(listed.grants[0].id.clone()))
        .await
        .unwrap();
    assert_eq!(revoked.revoked_count, 1);
    assert_eq!(engine.status().await.unwrap().active_leases, 0);
    let _ = engine.validate_lease(&granted.id).await.unwrap_err();
    let _ = engine
        .acquire(req.clone(), 2, Arc::new(AtomicBool::new(false)))
        .await
        .unwrap();
    assert_eq!(approval.calls.load(Ordering::SeqCst), 2);

    // Expired remembered grant must re-prompt.
    let now = protocol::wire::unix_ms().unwrap();
    let expiring_store =
        Arc::new(GrantStore::at_path(temp_dir.join("expiring-grants-v1.dpapi")).unwrap());
    let short_grant = RememberedGrant {
        id: uuid::Uuid::new_v4().to_string(),
        request: req.clone(),
        created_unix_ms: now.saturating_sub(1_000),
        expires_unix_ms: now + 80,
        lease_duration_millis: LEASE_MILLIS,
    };
    expiring_store.record(short_grant, now).unwrap();
    let expiry_approval = Arc::new(FakeApproval::default());
    let expiry_engine = Engine::new(
        Arc::new(FakeAdapter::default()),
        Arc::<FakeApproval>::clone(&expiry_approval),
        Arc::new(FakeStorage::default()),
    )
    .with_grant_store(expiring_store);
    time::sleep(Duration::from_millis(120)).await;
    let _ = expiry_engine
        .acquire(req, 3, Arc::new(AtomicBool::new(false)))
        .await
        .unwrap();
    assert_eq!(expiry_approval.calls.load(Ordering::SeqCst), 1);

    let _ = fs::remove_dir_all(&temp_dir);
}
#[test]
fn provider_conflicts_and_invalid_explicit_choices_never_fallback() {
    let _ = resolve_provider(Some("teamy-broker"), Some("teamy-broker")).unwrap_err();
    let _ = resolve_provider(None, None).unwrap_err();
    let _ = resolve_provider(Some("invalid"), None).unwrap_err();
    for name in [
        "teamy-broker",
        "windows-credential-manager",
        "well-known-file",
    ] {
        assert_eq!(resolve_provider(Some(name), None).unwrap(), name);
        assert_eq!(resolve_provider(None, Some(name)).unwrap(), name);
    }
}
#[test]
fn protocol_shape_compatibility_and_redaction() {
    let mut hello = Hello {
        version: protocol::VERSION,
        capabilities: protocol::CAPABILITIES.iter().map(|c| (*c).into()).collect(),
        instance_id: "synthetic".into(),
    };
    assert!(hello.compatible());
    hello.version += 1;
    assert!(!hello.compatible());
    hello.version = protocol::VERSION;
    hello.capabilities.pop();
    assert!(!hello.compatible());
    let request = Request {
        operation: "execute-arbitrary-command".into(),
        acquire: None,
        lease_id: None,
    };
    assert!(request.validate().is_err());
    assert!(!format!("{:?}", support::request(Backend::Memory)).contains("Synthetic"));
    let r = support::request(Backend::Memory);
    let text = facet_json::to_string(&r).unwrap();
    let roundtrip: protocol::AcquireRequest = facet_json::from_str(&text).unwrap();
    assert_eq!(r, roundtrip);
}
