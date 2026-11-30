//! The audit trail: one JSON line per decision, written before the reply, naming people and
//! sessions by UID alone. It's the only test in this binary that logs, since tracing caches which
//! callsites a subscriber wants across the threads tests run on.

mod common;

use common::{
    Captured, DEPLOYMENT, MODEL, NODE, World, denial, key_hash, name, remove, session, user,
};
use kube::ResourceExt;
use policy::Denial;

#[tokio::test]
async fn each_decision_is_audited_before_its_reply_by_uid_alone() {
    let mut world = World::new();
    let (captured, _guard) = Captured::install();

    let opened = world
        .control
        .open_request(&key_hash("key-a"), Some(&name(MODEL)))
        .unwrap();
    let after_open = captured.audit();
    world
        .control
        .dispatch(&key_hash("key-a"), opened.request, &name(DEPLOYMENT))
        .unwrap();
    let after_dispatch = captured.audit();
    world
        .control
        .complete_request(&key_hash("key-a"), opened.request)
        .unwrap();
    let after_complete = captured.audit();
    let refused = world
        .control
        .open_request(&key_hash("key-b"), Some(&name("unknown-model")));
    let after_refusal = captured.audit();
    let bobs = world
        .control
        .open_request(&key_hash("key-b"), None)
        .unwrap()
        .request;
    let bob = user("bob", &["finance"]);
    remove(&mut world.sessions, session("key-b", &bob, &["finance"]));
    assert_eq!(world.control.recheck().len(), 1);
    let after_cut = captured.audit();

    let counts = [
        &after_open,
        &after_dispatch,
        &after_complete,
        &after_refusal,
        &after_cut,
    ]
    .map(Vec::len);
    assert_eq!(
        counts,
        [1, 2, 3, 4, 6],
        "each line is written before its reply"
    );
    let granted = &after_complete[1];
    let alice = user("alice", &[]).uid().unwrap();
    for (field, value) in [
        ("event.name", "lemon8s.decision"),
        ("lemon8s.action", "granted"),
        ("lemon8s.decision", "allow"),
        ("user.id", alice.as_str()),
        ("gen_ai.conversation.id", "session-key-a"),
        ("lemon8s.label", "finance"),
        ("gen_ai.request.model", MODEL),
        ("lemon8s.deployment", DEPLOYMENT),
        ("k8s.node.name", NODE),
    ] {
        assert_eq!(granted[field], value, "{field} in {granted}");
    }
    assert_eq!(granted["lemon8s.request"], opened.request);
    assert_eq!(after_complete[2]["lemon8s.action"], "request_completed");
    assert!(matches!(
        denial(refused),
        Denial::NoDeploymentForLabel { .. }
    ));
    assert_eq!(after_refusal[3]["lemon8s.decision"], "forbid");
    assert_eq!(
        after_refusal[3]["lemon8s.reason"],
        "no_deployment_for_label"
    );
    let cut = &after_cut[5];
    for (field, value) in [
        ("lemon8s.action", "request_cut"),
        ("lemon8s.reason", "session_closed"),
        ("user.id", bob.uid().unwrap().as_str()),
        ("gen_ai.conversation.id", "session-key-b"),
    ] {
        assert_eq!(cut[field], value, "{field} in {cut}");
    }
    assert_eq!(cut["lemon8s.request"], bobs);

    for who in ["alice", "bob"] {
        assert!(!captured.text().contains(who), "{}", captured.text());
    }
}
