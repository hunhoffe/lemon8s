//! Requests opening, starting, and ending while users are revoked, sessions expire or are
//! replaced, and a watch goes stale, under many schedules of control's lock.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use k8s_openapi::api::core::v1::Node;
use k8s_openapi::api::discovery::v1::EndpointSlice;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{ObjectMeta, Time};
use k8s_openapi::jiff::{SignedDuration, Timestamp};
use kube::runtime::reflector::{self, store::Writer};
use kube::runtime::watcher;
use kube::{Api, Client, Resource, ResourceExt};
use policy::Denial;
use serde_json::Value;
use shuttle::rand::Rng;
use shuttle::scheduler::RandomScheduler;
use shuttle::{Config, Runner, thread};
use tokio::runtime::Runtime;

use super::{Control, STALE_AFTER, Stores};
use crate::crd::{Model, ModelDeployment, Session, SessionSpec, User, UserSpec};
use crate::wire::{KeyHash, Name};

const SCHEDULES: usize = 10_000;
const ANA: KeyHash = KeyHash([1; 32]);
const LEE: KeyHash = KeyHash([2; 32]);
const TELLER_1: KeyHash = KeyHash([3; 32]);

/// The JSON lines written through it.
#[derive(Clone, Default)]
struct Lines(Arc<Mutex<Vec<u8>>>);

impl io::Write for Lines {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Control with every cache listed: ana, lee, and teller-1, each holding a public session, and
/// one ready public engine.
struct World {
    control: Control,
    users: Writer<User>,
    sessions: Writer<Session>,
    ana: User,
    teller_1: User,
    anas: Session,
    lees: Session,
    teller_1s: Session,
}

/// A public session under `key`, owned by `owner`, created now and expiring in 30 minutes.
fn session(key: KeyHash, uid: &str, owner: &User) -> Session {
    Session {
        metadata: ObjectMeta {
            name: Some(String::from(key)),
            namespace: Some("lemonade".to_owned()),
            uid: Some(uid.to_owned()),
            creation_timestamp: Some(Time(Timestamp::now())),
            owner_references: owner.owner_ref(&()).map(|owner| vec![owner]),
            ..ObjectMeta::default()
        },
        spec: SessionSpec {
            label: Vec::new(),
            expires_at: Time(Timestamp::now() + SignedDuration::from_mins(30)),
        },
    }
}

fn world(client: Client) -> World {
    let meta = |name: &str| ObjectMeta {
        name: Some(name.to_owned()),
        namespace: Some("lemonade".to_owned()),
        uid: Some(format!("uid-{name}")),
        ..ObjectMeta::default()
    };
    let (users, mut users_writer) = reflector::store();
    let (sessions, mut sessions_writer) = reflector::store();
    let (models, mut models_writer) = reflector::store();
    let (deployments, mut deployments_writer) = reflector::store();
    let (nodes, mut nodes_writer) = reflector::store();
    let (endpoint_slices, mut slices_writer) = reflector::store();
    let control = Control::new(
        Stores {
            users,
            sessions,
            models,
            deployments,
            nodes,
            endpoint_slices,
            tools: reflector::store().0,
        },
        Api::namespaced(client, "lemonade"),
        "lemonade",
        Duration::from_secs(3600),
    );
    let user = |name: &str| User {
        metadata: meta(name),
        spec: UserSpec {
            clearance: Vec::new(),
        },
    };
    let (ana, lee, teller_1) = (user("ana"), user("lee"), user("teller-1"));
    let anas = session(ANA, "uid-anas", &ana);
    let lees = session(LEE, "uid-lees", &lee);
    let teller_1s = session(TELLER_1, "uid-teller-1s", &teller_1);
    let model: Model = serde_json::from_value(serde_json::json!({
        "metadata": meta("model"),
        "spec": {"name": "Model", "recipe": "llamacpp", "approvedFor": [], "checkpoints":
            {"main": {"checkpoint": "a/b:Q4_0", "files": {"b.gguf": "ab".repeat(32)}}}},
    }))
    .unwrap();
    let deployment: ModelDeployment = serde_json::from_value(serde_json::json!({
        "metadata": meta("engine"),
        "spec": {"node": "node", "model": "model", "trustedFor": [],
                 "engineService": {"name": "engine"}},
    }))
    .unwrap();
    let node: Node = serde_json::from_value(serde_json::json!({
        "metadata": {"name": "node", "uid": "uid-node"},
        "status": {"conditions": [{"type": "Ready", "status": "True"}]},
    }))
    .unwrap();
    let slice: EndpointSlice = serde_json::from_value(serde_json::json!({
        "metadata": {"name": "engine-x", "namespace": "lemonade",
                     "labels": {"kubernetes.io/service-name": "engine"}},
        "addressType": "IPv4",
        "endpoints": [{"addresses": ["10.0.0.1"], "conditions": {"ready": true},
                       "nodeName": "node"}],
        "ports": [{"name": "http", "port": 13305}],
    }))
    .unwrap();
    for user in [&ana, &lee, &teller_1] {
        users_writer.apply_watcher_event(&watcher::Event::Apply(user.clone()));
    }
    for session in [&anas, &lees, &teller_1s] {
        sessions_writer.apply_watcher_event(&watcher::Event::Apply(session.clone()));
    }
    models_writer.apply_watcher_event(&watcher::Event::Apply(model));
    deployments_writer.apply_watcher_event(&watcher::Event::Apply(deployment));
    nodes_writer.apply_watcher_event(&watcher::Event::Apply(node));
    slices_writer.apply_watcher_event(&watcher::Event::Apply(slice));
    control.observe::<User>(&Ok(watcher::Event::InitDone));
    control.observe::<Session>(&Ok(watcher::Event::InitDone));
    control.observe::<Model>(&Ok(watcher::Event::InitDone));
    control.observe::<ModelDeployment>(&Ok(watcher::Event::InitDone));
    control.observe::<Node>(&Ok(watcher::Event::InitDone));
    control.observe::<EndpointSlice>(&Ok(watcher::Event::InitDone));
    control.observe::<crate::crd::Tool>(&Ok(watcher::Event::InitDone));
    World {
        control,
        users: users_writer,
        sessions: sessions_writer,
        ana,
        teller_1,
        anas,
        lees,
        teller_1s,
    }
}

#[derive(Clone, Copy)]
enum End {
    Complete,
    Fail,
    /// Still streaming when the schedule ends.
    Stream,
    /// Still waiting to start when the schedule ends.
    Hold,
}

/// A gateway serving one request under `key`: opens it, dispatches it, and ends it as `end`
/// says; once ended, ending it again must find it gone.
fn client(control: &Control, key: &KeyHash, end: End) {
    let Ok(opened) = control.open_request(key, None) else {
        return;
    };
    if let End::Hold = end {
        return;
    }
    let granted = control.dispatch(key, opened.request, &Name::new("engine").unwrap());
    match (end, granted) {
        (End::Stream, Ok(_)) => return,
        (End::Complete, Ok(_)) => drop(control.complete_request(key, opened.request)),
        _ => drop(control.fail_request(key, opened.request)),
    }
    for again in [
        control.complete_request(key, opened.request),
        control.fail_request(key, opened.request),
    ] {
        assert_eq!(again.unwrap_err().denial, Some(Denial::UnknownRequest));
    }
}

type Revoke = Box<dyn FnOnce() + Send>;

/// Runs four clients, with keys and ends the schedule picks, beside `revokers` until they
/// finish. Then checks the audit lines in `lines`.
fn run(control: &Control, revokers: Vec<Revoke>, lines: &Lines) {
    let mut rng = shuttle::rand::thread_rng();
    let ends = [End::Complete, End::Fail, End::Stream, End::Hold];
    let mut threads = Vec::new();
    for key in [
        ANA,
        LEE,
        TELLER_1,
        [ANA, LEE, TELLER_1][rng.gen_range(0..3)],
    ] {
        let (control, end) = (control.clone(), ends[rng.gen_range(0..ends.len())]);
        threads.push(thread::spawn(move || client(&control, &key, end)));
    }
    threads.extend(revokers.into_iter().map(thread::spawn));
    for thread in threads {
        thread.join().unwrap();
    }

    let requests = control.inner.requests.lock();
    let text = String::from_utf8(lines.0.lock().unwrap().clone()).unwrap();
    let mut revoked = BTreeSet::new();
    let mut opened_under = BTreeMap::new();
    let mut ends: BTreeMap<u64, Vec<String>> = BTreeMap::new();
    for line in text.lines() {
        let line: Value = serde_json::from_str(line).unwrap();
        if let Some(session) = line["revoked"].as_str() {
            revoked.insert(session.to_owned());
        }
        let allowed = line["l8s.decision"] == "allow";
        let action = line["l8s.action"].as_str().unwrap_or_default();
        let session = line["gen_ai.conversation.id"].as_str().unwrap_or_default();
        let Some(id) = line["l8s.request"].as_u64() else {
            continue;
        };
        match action {
            "request_opened" if allowed => {
                assert!(
                    !revoked.contains(session),
                    "opened after revocation\n{text}"
                );
                opened_under.insert(id, session.to_owned());
                ends.entry(id).or_default();
            }
            "granted" if allowed => {
                assert_eq!(Some(&session.to_owned()), opened_under.get(&id), "{text}");
                assert!(
                    !revoked.contains(session),
                    "granted after revocation\n{text}"
                );
            }
            "request_completed" | "request_failed" => {
                ends.entry(id).or_default().push(action.to_owned());
            }
            _ => {}
        }
    }
    for (id, ended) in &ends {
        let open = usize::from(requests.open.contains_key(id));
        assert_eq!(
            ended.len() + open,
            1,
            "request {id} ended {ended:?}\n{text}"
        );
    }
}

/// Ana's `User` is deleted; lee's session expires; teller-1's session is deleted, as a sweep
/// deletes it, and created again under the same key. Each runs in a thread of its own and logs
/// the session it revokes as soon as the cache has the change.
fn revocations(world: World) -> Vec<Revoke> {
    let World {
        control,
        mut users,
        sessions,
        ana,
        teller_1,
        anas,
        mut lees,
        teller_1s,
    } = world;
    let sessions = Arc::new(Mutex::new(sessions));
    let deleting_ana: Revoke = Box::new({
        let control = control.clone();
        move || {
            users.apply_watcher_event(&watcher::Event::Delete(ana.clone()));
            tracing::event!(target: "schedules", tracing::Level::INFO, revoked = anas.uid());
            thread::yield_now();
            control.observe(&Ok(watcher::Event::Delete(ana)));
        }
    });
    let expiring_lee: Revoke = Box::new({
        let sessions = sessions.clone();
        move || {
            // A session never changes, so this write stands in for the clock passing its expiry.
            lees.spec.expires_at = Time(Timestamp::now() - SignedDuration::from_secs(1));
            let expired = watcher::Event::Apply(lees.clone());
            sessions.lock().unwrap().apply_watcher_event(&expired);
            tracing::event!(target: "schedules", tracing::Level::INFO, revoked = lees.uid());
        }
    });
    let replacing_teller_1: Revoke = Box::new(move || {
        let deleted = watcher::Event::Delete(teller_1s.clone());
        sessions.lock().unwrap().apply_watcher_event(&deleted);
        tracing::event!(target: "schedules", tracing::Level::INFO, revoked = teller_1s.uid());
        thread::yield_now();
        control.observe(&Ok(deleted));
        let again = watcher::Event::Apply(session(TELLER_1, "uid-teller-1s-again", &teller_1));
        sessions.lock().unwrap().apply_watcher_event(&again);
        control.observe(&Ok(again));
    });
    vec![deleting_ana, expiring_lee, replacing_teller_1]
}

/// The `User` watch fails and stays failing past `STALE_AFTER`, by the paused clock.
fn stale_watch(world: World, runtime: &Runtime) -> Vec<Revoke> {
    let handle = runtime.handle().clone();
    vec![Box::new(move || {
        world
            .control
            .observe::<User>(&Err(watcher::Error::NoResourceVersion));
        thread::yield_now();
        // Crossing `STALE_AFTER` is a moment, not a cache write, so a decision that read the
        // clock just before may still grant, and nothing is logged as revoked.
        handle.block_on(tokio::time::advance(STALE_AFTER));
    })]
}

/// What every schedule of a test shares: the log, a paused clock, and the client control's
/// sweep would delete through, which no schedule calls.
struct Fixture {
    lines: Lines,
    runtime: Runtime,
    client: Client,
}

/// Runs `schedule` under shuttle's random scheduler, on stacks deep enough for kube and serde in
/// a debug build. Shuttle keeps a subscriber set inside a task to that task, so the log's is set
/// here, outside them all.
fn check(schedule: impl Fn(&Fixture) + Send + Sync + 'static) {
    let lines = Lines::default();
    let writer = lines.clone();
    let log = tracing_subscriber::fmt()
        .json()
        .flatten_event(true)
        .with_max_level(tracing::Level::INFO)
        .with_writer(move || writer.clone())
        .finish();
    let _log = tracing::subscriber::set_default(log);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap();
    let entered = runtime.enter();
    let client =
        Client::try_from(kube::Config::new("http://127.0.0.1:1".parse().unwrap())).unwrap();
    drop(entered);
    let fixture = Fixture {
        lines,
        runtime,
        client,
    };
    let mut config = Config::new();
    config.stack_size = 1 << 20;
    Runner::new(RandomScheduler::new(SCHEDULES), config).run(move || {
        fixture.lines.0.lock().unwrap().clear();
        let _entered = fixture.runtime.enter();
        schedule(&fixture);
    });
}

#[test]
fn requests_end_once_and_none_is_granted_after_a_revocation_an_expiry_or_a_replaced_session() {
    check(|fixture| {
        let world = world(fixture.client.clone());
        let control = world.control.clone();
        run(&control, revocations(world), &fixture.lines);
    });
}

#[test]
fn requests_end_once_while_a_watch_goes_stale() {
    check(|fixture| {
        let world = world(fixture.client.clone());
        let control = world.control.clone();
        run(
            &control,
            stale_watch(world, &fixture.runtime),
            &fixture.lines,
        );
    });
}
