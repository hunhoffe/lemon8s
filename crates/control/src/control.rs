use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use k8s_openapi::api::core::v1::Node;
use k8s_openapi::api::discovery::v1::EndpointSlice;
use k8s_openapi::jiff::Timestamp;
use kube::api::{Api, DeleteParams, Preconditions};
use kube::runtime::reflector::{ObjectRef, Store};
use kube::runtime::watcher;
use kube::{Resource, ResourceExt};
use policy::{Denial, Label};
use tokio::sync::watch;
use tokio::time::Instant;

use crate::call::{Candidate, Cut, ErrorCode, ErrorReply, ListedModel, ModelList, RequestOpened};
use crate::crd::{Model, ModelDeployment, Session, Tool, User};
use crate::sync::Mutex;
use crate::watch::api_failure;
use crate::wire::{KeyHash, Name};

mod tools;

pub use tools::{AGENTGATEWAY_PORT, TAGS_HEADER};

/// How long a kind may fail before control stops deciding from its cache. An API server that
/// stops answering fails each kind's round-trip within 15 s, so while it doesn't answer, a
/// revocation takes effect within 80 s.
pub const STALE_AFTER: Duration = Duration::from_secs(60);
/// The longest a session lives unless the operator sets another maximum: 30 days.
pub const DEFAULT_MAX_SESSION_LIFETIME: Duration = Duration::from_hours(30 * 24);
/// The kinds `Control::start` watches, one per field of `Stores`.
const WATCHED: usize = 7;
/// The conditions control writes into a `ModelDeployment`'s or a `Tool`'s status.
pub(crate) const CONDITION_TYPES: [&str; 2] = ["Accepted", "Ready"];

/// The caches control decides from: kube's reflector stores, one per kind.
#[derive(Clone)]
pub struct Stores {
    pub users: Store<User>,
    pub sessions: Store<Session>,
    pub models: Store<Model>,
    pub deployments: Store<ModelDeployment>,
    pub nodes: Store<Node>,
    pub endpoint_slices: Store<EndpointSlice>,
    pub tools: Store<Tool>,
}

/// The policy decision point, run inside the gateway's process. It decides on metadata only:
/// every argument is a `Name`, a `KeyHash`, or a request number, so no call can carry prompt or
/// output content.
#[derive(Clone)]
pub struct Control {
    inner: Arc<Inner>,
}

struct Inner {
    namespace: String,
    max_session_lifetime: Duration,
    stores: Stores,
    sessions: Api<Session>,
    requests: Mutex<Requests>,
    /// Ticks on each change that can end an open request.
    cuts: watch::Sender<u64>,
    /// Ticks on every change to the caches, and when a watch fails or recovers: the timer
    /// re-reads its next deadline.
    updates: watch::Sender<u64>,
    /// The kinds whose watch has listed everything once.
    listed: watch::Sender<BTreeSet<String>>,
    /// Since when each failing watch has failed, by kind.
    failing: Mutex<BTreeMap<String, Instant>>,
}

#[derive(Default)]
struct Requests {
    next: u64,
    open: BTreeMap<u64, Request>,
}

impl Requests {
    /// `request`, if `holder`'s session owns it as the same object it was opened under: a
    /// gateway acts only on requests of sessions whose keys pass through it.
    fn of(&mut self, request: u64, holder: &Holder) -> Option<&mut Request> {
        self.open.get_mut(&request).filter(|r| {
            r.session == holder.session.name_any() && r.session_uid == holder.session.uid()
        })
    }
}

struct Request {
    /// The `Session`'s name: its key hash.
    session: String,
    session_uid: Option<String>,
    user_uid: Option<String>,
    /// The model the client named, which every deployment it starts on must serve.
    model: Option<String>,
    started: Option<Started>,
}

/// What a started request runs on, by UID: any of them deleted and created again cuts it.
struct Started {
    deployment: String,
    deployment_uid: Option<String>,
    model_uid: Option<String>,
    node_uid: Option<String>,
}

/// A session and the person it belongs to, as the caches have them now.
struct Holder {
    session: Arc<Session>,
    user: Arc<User>,
    label: Label,
}

/// A `ModelDeployment` with its `Model` and Node resolved, as control places work on it.
struct Engine {
    name: String,
    uid: Option<String>,
    model_uid: Option<String>,
    model_created: Option<Timestamp>,
    served: String,
    /// The one label it serves: its `trustedFor` within its `Model`'s `approvedFor`.
    label: Label,
    node: String,
    node_uid: Option<String>,
    /// The Node as one read of the cache had it, which both `node_uid` and readiness come from.
    node_seen: Option<Arc<Node>>,
}

impl Candidate {
    fn new(engine: Engine, endpoint: String) -> Self {
        Self {
            deployment: engine.name,
            model: engine.served,
            model_created: engine.model_created,
            node: engine.node,
            endpoint,
        }
    }
}

/// Why control doesn't place work on a `ModelDeployment` at all.
enum Unaccepted {
    ModelNotFound,
    DuplicateModelName { served: String },
}

/// Why an accepted engine can't take work now.
enum Unready {
    NodeNotFound,
    NodeNotReady,
    NodeCordoned,
    NoEngineService,
    NoEndpointSlices { service: String },
    EndpointNotReady { service: String },
    EndpointOnOtherNode { service: String },
    EndpointWithoutPort { service: String },
}

impl Control {
    /// Control over `stores`, deleting expired sessions through `sessions`; no session lives past
    /// `max_session_lifetime` from its creation. A caller that fills `stores` itself passes each
    /// event to `observe`, as `start`'s watches do.
    pub fn new(
        stores: Stores,
        sessions: Api<Session>,
        namespace: &str,
        max_session_lifetime: Duration,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                namespace: namespace.to_owned(),
                max_session_lifetime,
                stores,
                sessions,
                requests: Mutex::default(),
                cuts: watch::Sender::new(0),
                updates: watch::Sender::new(0),
                listed: watch::Sender::new(BTreeSet::new()),
                failing: Mutex::default(),
            }),
        }
    }

    /// Changes whenever something might end an open request: a change in Kubernetes, a session's
    /// expiry, or a watch failing for `STALE_AFTER`. On each change, the gateway marks it seen, as
    /// `changed()` does, and then calls `recheck`. Marking it after would lose a change made
    /// during the recheck, and its cut.
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.inner.cuts.subscribe()
    }

    pub(crate) fn updates(&self) -> watch::Receiver<u64> {
        self.inner.updates.subscribe()
    }

    /// Records an event of `K`'s watch, once its store has applied it.
    pub fn observe<K>(&self, event: &Result<watcher::Event<K>, watcher::Error>)
    where
        K: Resource<DynamicType = ()>,
    {
        let kind = K::kind(&());
        let cuts = match event {
            Err(_) => {
                self.failed(&kind);
                return;
            }
            // kube's watcher starts each list with `Init` before it reaches the API server, so
            // only a complete list, or a change, shows that the watch works again.
            Ok(watcher::Event::Init | watcher::Event::InitApply(_)) => return,
            Ok(watcher::Event::InitDone) => {
                self.inner
                    .listed
                    .send_if_modified(|kinds| kinds.insert(kind.to_string()));
                true
            }
            Ok(watcher::Event::Delete(_)) => true,
            Ok(watcher::Event::Apply(object)) => match kind.as_ref() {
                // Readiness gates only new work, and only a deleted node cuts. A tool call is
                // decided once, as it arrives.
                "Node" | "EndpointSlice" | "Tool" => false,
                // A new session revokes nothing; one being deleted or losing its owner does.
                "Session" => {
                    object.meta().deletion_timestamp.is_some()
                        || object.owner_references().len() != 1
                }
                _ => true,
            },
        };
        self.inner.failing.lock().remove(kind.as_ref());
        self.inner.updates.send_modify(|count| *count += 1);
        if cuts {
            self.inner.cuts.send_modify(|count| *count += 1);
        }
    }

    /// Records that `kind`'s watch, or a round-trip for it, failed. The first failure's time
    /// stands until the watch shows it works again.
    pub(crate) fn failed(&self, kind: &str) {
        let new = {
            let mut failing = self.inner.failing.lock();
            let new = !failing.contains_key(kind);
            failing.entry(kind.to_owned()).or_insert_with(Instant::now);
            new
        };
        if new {
            self.inner.updates.send_modify(|count| *count += 1);
        }
    }

    /// Waits until every cache holds a complete list, which a decision needs: until then, a
    /// missing object reads as deleted.
    // Not `Store::wait_until_ready`, which wakes one waiter only: kube-rs/kube#2180.
    pub async fn synced(&self) {
        let mut listed = self.inner.listed.subscribe();
        drop(listed.wait_for(|kinds| kinds.len() == WATCHED).await);
    }

    /// Whether the caches can be decided from: all listed, and no watch failing past
    /// `STALE_AFTER`. The gateway's readiness.
    pub fn current(&self) -> Result<(), ErrorCode> {
        let listed = self.inner.listed.borrow().len() == WATCHED;
        let stale = self
            .inner
            .failing
            .lock()
            .values()
            .any(|since| since.elapsed() >= STALE_AFTER);
        if listed && !stale {
            Ok(())
        } else {
            Err(ErrorCode::Unavailable)
        }
    }

    fn get<K>(&self, store: &Store<K>, name: &str) -> Option<Arc<K>>
    where
        K: Resource<DynamicType = ()> + Clone,
    {
        store.get(&ObjectRef::new(name).within(&self.inner.namespace))
    }

    /// The session holding `key`, if it's live and its `User` is the one it was created for.
    fn holder(&self, key: &KeyHash) -> Result<Holder, ErrorReply> {
        self.current()?;
        let session = self
            .get(&self.inner.stores.sessions, &String::from(*key))
            .filter(|s| s.meta().deletion_timestamp.is_none())
            .ok_or(ErrorCode::InvalidApiKey)?;
        self.unexpired(&session)?;
        let user = self.owner(&session).map_err(|_| ErrorCode::InvalidApiKey)?;
        let label = Label::new(&session.spec.label);
        Ok(Holder {
            session,
            user,
            label,
        })
    }

    /// Whether `session` is before its `expiresAt`, and that within the maximum lifetime from
    /// its creation, whatever created it.
    fn unexpired(&self, session: &Session) -> Result<(), Denial> {
        let expires_at = session.spec.expires_at.0;
        if expires_at <= Timestamp::now() {
            return Err(Denial::SessionExpired);
        }
        let latest = self.latest(session);
        if expires_at > latest {
            return Err(Denial::ExpiryBeyondMaximum {
                latest: latest.to_string(),
            });
        }
        Ok(())
    }

    /// The latest `session` may expire: its creation plus the maximum lifetime.
    fn latest(&self, session: &Session) -> Timestamp {
        session
            .creation_timestamp()
            .map_or_else(Timestamp::now, |t| t.0)
            .checked_add(self.inner.max_session_lifetime)
            .unwrap_or(Timestamp::MAX)
    }

    /// The session's one owner, a `User` that is neither being deleted nor deleted and created
    /// again.
    fn owner(&self, session: &Session) -> Result<Arc<User>, Denial> {
        let [owner] = session.owner_references() else {
            return Err(Denial::UserRevoked);
        };
        if owner.kind != User::kind(&()) || owner.api_version != User::api_version(&()) {
            return Err(Denial::UserRevoked);
        }
        self.get(&self.inner.stores.users, &owner.name)
            .filter(|u| {
                u.uid().as_ref() == Some(&owner.uid) && u.meta().deletion_timestamp.is_none()
            })
            .ok_or(Denial::UserRevoked)
    }

    /// The deployment's engine, unless its `Model` is missing or an older `Model` is served
    /// under the same name.
    fn engine(&self, deployment: &ModelDeployment) -> Result<Engine, Unaccepted> {
        let spec = &deployment.spec;
        let model = self
            .get(&self.inner.stores.models, &spec.model)
            .ok_or(Unaccepted::ModelNotFound)?;
        let older = self.inner.stores.models.find(|other| {
            other.spec.name == model.spec.name
                && (other.creation_timestamp(), other.name_any())
                    < (model.creation_timestamp(), model.name_any())
        });
        if older.is_some() {
            return Err(Unaccepted::DuplicateModelName {
                served: model.spec.name.clone(),
            });
        }
        let node_seen = self.get(&self.inner.stores.nodes, &spec.node);
        Ok(Engine {
            name: deployment.name_any(),
            uid: deployment.uid(),
            model_uid: model.uid(),
            model_created: model.creation_timestamp().map(|t| t.0),
            served: model.spec.name.clone(),
            label: Label::new(&spec.trusted_for).meet(&Label::new(&model.spec.approved_for)),
            node: spec.node.clone(),
            node_uid: node_seen.as_ref().and_then(|n| n.uid()),
            node_seen,
        })
    }

    /// The engine's address and port, from a ready endpoint of its Service on its node.
    fn readiness(&self, deployment: &ModelDeployment, engine: &Engine) -> Result<String, Unready> {
        let spec = &deployment.spec;
        // A stream is cut when its node's UID changes, so a node needs one to take work.
        let node = engine
            .node_seen
            .as_ref()
            .filter(|_| engine.node_uid.is_some())
            .ok_or(Unready::NodeNotFound)?;
        let ready = node
            .status
            .as_ref()
            .and_then(|s| s.conditions.as_ref())
            .is_some_and(|c| c.iter().any(|c| c.type_ == "Ready" && c.status == "True"));
        if !ready {
            return Err(Unready::NodeNotReady);
        }
        if node.spec.as_ref().and_then(|s| s.unschedulable) == Some(true) {
            return Err(Unready::NodeCordoned);
        }
        let service = spec
            .engine_service
            .as_ref()
            .ok_or(Unready::NoEngineService)?
            .name
            .clone();
        let slices = self.inner.stores.endpoint_slices.state_filter(|slice| {
            slice.labels().get("kubernetes.io/service-name") == Some(&service)
        });
        if slices.is_empty() {
            return Err(Unready::NoEndpointSlices { service });
        }
        let ready: Vec<(Option<&str>, Option<&String>, Option<i32>)> = slices
            .iter()
            .flat_map(|s| {
                let ports = s.ports.iter().flatten();
                let port = ports
                    .clone()
                    .find(|p| p.name.as_deref() == Some("http"))
                    .or_else(|| ports.clone().next().filter(|_| ports.count() == 1))
                    .and_then(|p| p.port);
                s.endpoints
                    .iter()
                    .flatten()
                    // Unset means ready, as kube-proxy reads it.
                    .filter(|e| e.conditions.as_ref().and_then(|c| c.ready) != Some(false))
                    .map(move |e| (e.node_name.as_deref(), e.addresses.first(), port))
            })
            .collect();
        // A pod that turned ready on another node before control saw it could be anything there.
        if ready.is_empty() {
            Err(Unready::EndpointNotReady { service })
        } else if ready.iter().any(|(on, ..)| *on != Some(spec.node.as_str())) {
            Err(Unready::EndpointOnOtherNode { service })
        } else {
            ready
                .into_iter()
                .filter_map(|(_, address, port)| Some((address?, port?)))
                .min()
                .map(|(address, port)| {
                    if address.contains(':') {
                        format!("[{address}]:{port}")
                    } else {
                        format!("{address}:{port}")
                    }
                })
                .ok_or(Unready::EndpointWithoutPort { service })
        }
    }

    /// Every accepted engine that `wanted` keeps, by name, with its readiness, which is looked
    /// up only for those.
    fn engines(&self, wanted: impl Fn(&Engine) -> bool) -> Vec<(Engine, Result<String, Unready>)> {
        let mut engines: Vec<(Engine, Result<String, Unready>)> = self
            .inner
            .stores
            .deployments
            .state()
            .iter()
            .filter_map(|d| {
                let engine = self.engine(d).ok().filter(&wanted)?;
                let readiness = self.readiness(d, &engine);
                Some((engine, readiness))
            })
            .collect();
        engines.sort_by(|a, b| a.0.name.cmp(&b.0.name));
        engines
    }

    /// The deployment's `Accepted` and `Ready` conditions, as (type, status, reason, message).
    pub(crate) fn conditions(
        &self,
        deployment: &ModelDeployment,
    ) -> [(&'static str, bool, &'static str, String); 2] {
        let [accepted, ready] = CONDITION_TYPES;
        let engine = match self.engine(deployment) {
            Ok(engine) => engine,
            Err(unaccepted) => {
                let (reason, message) = match unaccepted {
                    Unaccepted::ModelNotFound => (
                        "ModelNotFound",
                        "spec.model names no Model in this namespace".to_owned(),
                    ),
                    Unaccepted::DuplicateModelName { served } => (
                        "DuplicateModelName",
                        format!("an older Model is already served as {served}"),
                    ),
                };
                return [
                    (accepted, false, reason, message),
                    (ready, false, "NotAdmitted", String::new()),
                ];
            }
        };
        let serves = if engine.label == Label::public() {
            "serves public sessions only".to_owned()
        } else {
            format!("serves only sessions labeled {}", engine.label)
        };
        let node = &deployment.spec.node;
        let (status, reason, message) = match self.readiness(deployment, &engine) {
            Ok(_) => (true, "EngineReady", String::new()),
            Err(Unready::NodeNotFound) => (false, "NodeNotFound", format!("no Node {node}")),
            Err(Unready::NodeNotReady) => {
                (false, "NodeNotReady", format!("Node {node} isn't Ready"))
            }
            Err(Unready::NodeCordoned) => {
                (false, "NodeCordoned", format!("Node {node} is cordoned"))
            }
            Err(Unready::NoEngineService) => (
                false,
                "NoEngineService",
                "spec.engineService is unset, so control has no readiness signal".to_owned(),
            ),
            Err(Unready::NoEndpointSlices { service }) => (
                false,
                "NoEndpointSlices",
                format!("Service {service} has no EndpointSlice"),
            ),
            Err(Unready::EndpointNotReady { service }) => (
                false,
                "EndpointNotReady",
                format!("Service {service} has no ready endpoint"),
            ),
            Err(Unready::EndpointOnOtherNode { service }) => (
                false,
                "EndpointOnOtherNode",
                format!("Service {service} has ready endpoints on Nodes other than {node}"),
            ),
            Err(Unready::EndpointWithoutPort { service }) => (
                false,
                "EndpointWithoutPort",
                format!(
                    "Service {service}'s ready endpoints have no address, or no port named http or only port"
                ),
            ),
        };
        [
            (accepted, true, "Applied", serves),
            (ready, status, reason, message),
        ]
    }

    /// Whether `key` holds a live session whose `User` still exists, and the session's label;
    /// decides nothing else.
    pub fn check_key(&self, key: &KeyHash) -> Result<Label, ErrorReply> {
        self.holder(key).map(|holder| holder.label)
    }

    /// Arrival-time authorization, before any prompt leaves the gateway: the request starts
    /// unbound, with the deployments it may run on. An explicit model with none is refused (no
    /// substitution); automatic routing (`model: None`) with none returns empty candidates.
    pub fn open_request(
        &self,
        key: &KeyHash,
        model: Option<&Name>,
    ) -> Result<RequestOpened, ErrorReply> {
        // Held from the first read of the caches to the audit line: a recheck after a change
        // runs either before this, which then reads the change, or after, and sees the request.
        let mut requests = self.inner.requests.lock();
        let holder = self.holder(key)?;
        let audit = Audit {
            model: model.map(Name::as_str),
            ..Audit::of("request_opened", &holder)
        };
        let (candidates, unready) = match self.candidates(&holder, model) {
            Ok(found) => found,
            Err(refused) => {
                if let Some(denial) = &refused.denial {
                    audit.write(Err(denial));
                }
                return Err(refused);
            }
        };
        let request = requests.next;
        requests.next += 1;
        requests.open.insert(
            request,
            Request {
                session: holder.session.name_any(),
                session_uid: holder.session.uid(),
                user_uid: holder.user.uid(),
                model: model.map(|m| m.as_str().to_owned()),
                started: None,
            },
        );
        Audit {
            request: Some(request),
            ..audit
        }
        .write(Ok(()));
        drop(requests);
        Ok(RequestOpened {
            request,
            session: holder.session.uid().unwrap_or_default(),
            label: holder.label,
            candidates,
            unready,
        })
    }

    /// The ready deployments the session may use, and the unready ones it could.
    fn candidates(
        &self,
        holder: &Holder,
        model: Option<&Name>,
    ) -> Result<(Vec<Candidate>, Vec<String>), ErrorReply> {
        policy::within_clearance(&holder.label, &Label::new(&holder.user.spec.clearance))?;
        let (ready, unready): (Vec<_>, Vec<_>) = self
            .engines(|e| {
                model.is_none_or(|m| e.served == m.as_str())
                    && policy::serves(&holder.label, &e.label).is_ok()
            })
            .into_iter()
            .partition(|(_, readiness)| readiness.is_ok());
        let unready: Vec<String> = unready.into_iter().map(|(e, _)| e.name).collect();
        if let Some(m) = model
            && ready.is_empty()
        {
            if unready.is_empty() {
                return Err(Denial::NoDeploymentForLabel {
                    model: m.as_str().to_owned(),
                }
                .into());
            }
            return Err(ErrorReply {
                code: ErrorCode::NotReady,
                denial: None,
                unready,
            });
        }
        let ready = ready
            .into_iter()
            .filter_map(|(e, endpoint)| Some(Candidate::new(e, endpoint.ok()?)))
            .collect();
        Ok((ready, unready))
    }

    /// The models the key's session may use now, without opening a request.
    pub fn list_models(&self, key: &KeyHash) -> Result<ModelList, ErrorReply> {
        let holder = self.holder(key)?;
        let models: BTreeSet<ListedModel> = self
            .candidates(&holder, None)?
            .0
            .into_iter()
            .map(|c| ListedModel {
                name: c.model,
                created: c.model_created,
            })
            .collect();
        Ok(ModelList {
            session: holder.session.uid().unwrap_or_default(),
            label: holder.label,
            models: models.into_iter().collect(),
        })
    }

    /// Re-authorizes the request, binds it to `deployment` and starts it. Returns the deployment
    /// as it authorized it, endpoint included, which may have changed since the request
    /// opened. Register the request's stream before calling this: a cut can arrive before it
    /// returns.
    pub fn dispatch(
        &self,
        key: &KeyHash,
        request: u64,
        deployment: &Name,
    ) -> Result<Candidate, ErrorReply> {
        // Under the lock from the first read of the caches, a recheck sees the request either
        // unstarted, before this reads them, or started, and can't audit its cut before this
        // audits the grant.
        let mut requests = self.inner.requests.lock();
        let holder = self.holder(key)?;
        let Some(open) = requests.of(request, &holder) else {
            return Err(Denial::UnknownRequest.into());
        };
        let placed = if open.started.is_some() {
            Err(Denial::RequestNotUnstarted)
        } else {
            self.place(&holder, deployment.as_str())
                .and_then(|(engine, endpoint)| match &open.model {
                    Some(model) if *model != engine.served => {
                        Err(Denial::DeploymentServesOtherModel {
                            model: model.clone(),
                        })
                    }
                    _ => Ok((engine, endpoint)),
                })
                .inspect(|(engine, _)| {
                    open.started = Some(Started {
                        deployment: engine.name.clone(),
                        deployment_uid: engine.uid.clone(),
                        model_uid: engine.model_uid.clone(),
                        node_uid: engine.node_uid.clone(),
                    });
                })
        };
        let audit = Audit {
            request: Some(request),
            deployment: Some(deployment.as_str()),
            ..Audit::of("granted", &holder)
        };
        match placed {
            Ok((engine, endpoint)) => {
                Audit {
                    model: Some(&engine.served),
                    node: Some(&engine.node),
                    ..audit
                }
                .write(Ok(()));
                Ok(Candidate::new(engine, endpoint))
            }
            Err(denial) => {
                audit.write(Err(&denial));
                Err(denial.into())
            }
        }
    }

    fn place(&self, holder: &Holder, deployment: &str) -> Result<(Engine, String), Denial> {
        let clearance = Label::new(&holder.user.spec.clearance);
        policy::within_clearance(&holder.label, &clearance)?;
        let deployment = self
            .get(&self.inner.stores.deployments, deployment)
            .ok_or(Denial::UnknownDeployment)?;
        let engine = self
            .engine(&deployment)
            .map_err(|_| Denial::UnknownDeployment)?;
        policy::serves(&holder.label, &engine.label)?;
        match self.readiness(&deployment, &engine) {
            Ok(endpoint) => Ok((engine, endpoint)),
            Err(Unready::NodeNotFound | Unready::NodeNotReady | Unready::NodeCordoned) => {
                Err(Denial::NodeNotReady { node: engine.node })
            }
            Err(_) => Err(Denial::DeploymentNotReady {
                deployment: engine.name,
            }),
        }
    }

    /// Whether `request`'s session may still use it: the same live, unexpired session, its
    /// `User`, its clearance, and, once it has started, the same deployment, `Model`, and node,
    /// still serving exactly the session's label. Readiness isn't checked again, so a started
    /// stream finishes on a node that has since gone not ready or been cordoned.
    fn still_allowed(&self, request: &Request) -> Result<(), Denial> {
        let session = self
            .get(&self.inner.stores.sessions, &request.session)
            .filter(|s| s.uid() == request.session_uid && s.meta().deletion_timestamp.is_none())
            .ok_or(Denial::SessionClosed)?;
        self.unexpired(&session)?;
        let user = self.owner(&session)?;
        let label = Label::new(&session.spec.label);
        let clearance = Label::new(&user.spec.clearance);
        policy::within_clearance(&label, &clearance)?;
        let Some(started) = &request.started else {
            return Ok(());
        };
        let deployment = self
            .get(&self.inner.stores.deployments, &started.deployment)
            .ok_or(Denial::UnknownDeployment)?;
        let engine = self
            .engine(&deployment)
            .map_err(|_| Denial::UnknownDeployment)?;
        policy::serves(&label, &engine.label)?;
        let same = engine.uid == started.deployment_uid
            && engine.model_uid == started.model_uid
            && engine.node_uid == started.node_uid;
        if same {
            Ok(())
        } else {
            Err(Denial::RequestCut)
        }
    }

    /// Ends a started request opened under `key`, and returns whether its session could still
    /// use it. A cut, a completion, or a failure ends a request once: the others find it gone.
    /// Ending needs neither a live session nor a current cache.
    pub fn complete_request(&self, key: &KeyHash, request: u64) -> Result<(), ErrorReply> {
        let mut requests = self.inner.requests.lock();
        let checked = match requests.open.get(&request) {
            Some(r) if r.session == String::from(*key) => match r.started {
                None => return Err(Denial::RequestNotStarted.into()),
                Some(_) => self
                    .current()
                    .map_err(|_| Denial::WatchFailing)
                    .and_then(|()| self.still_allowed(r)),
            },
            _ => return Err(Denial::UnknownRequest.into()),
        };
        if let Some(ended) = requests.open.remove(&request) {
            Audit::ended("request_completed", request, &ended).write(checked.as_ref().copied());
        }
        checked.map_err(ErrorReply::from)
    }

    /// Ends a request opened under `key` that didn't complete, started or not, without checking
    /// it again, and whatever has become of its session.
    pub fn fail_request(&self, key: &KeyHash, request: u64) -> Result<(), ErrorReply> {
        let mut requests = self.inner.requests.lock();
        if requests
            .open
            .get(&request)
            .is_none_or(|r| r.session != String::from(*key))
        {
            return Err(Denial::UnknownRequest.into());
        }
        if let Some(ended) = requests.open.remove(&request) {
            Audit::ended("request_failed", request, &ended).write(Ok(()));
        }
        Ok(())
    }

    /// Checks every open request against the caches as they are now, and ends those that no
    /// longer pass: a deleted, expired, or replaced session or `User`; a narrowed clearance; a
    /// deployment that now serves another label; a deleted or replaced deployment, `Model`, or
    /// node. While a watch has failed past `STALE_AFTER`, it ends them all. A cut can name a
    /// request whose `dispatch` hasn't returned yet, so register each stream before dispatching
    /// it. Each call that opens, starts, or ends a request reads the caches only while it holds
    /// the requests, as this does, so it runs wholly before or after a recheck.
    #[must_use = "the requests it returns are already ended: cut their streams"]
    pub fn recheck(&self) -> Vec<Cut> {
        let ended: Vec<(u64, Request, Denial)> = {
            let mut requests = self.inner.requests.lock();
            let current = self.current();
            let failing: Vec<(u64, Denial)> = requests
                .open
                .iter()
                .filter_map(|(id, r)| {
                    let checked = match current {
                        Ok(()) => self.still_allowed(r),
                        Err(_) => Err(Denial::WatchFailing),
                    };
                    checked.err().map(|d| (*id, d))
                })
                .collect();
            failing
                .into_iter()
                .filter_map(|(id, denial)| Some((id, requests.open.remove(&id)?, denial)))
                .collect()
        };
        ended
            .into_iter()
            .map(|(id, request, denial)| {
                Audit::ended("request_cut", id, &request).write(Err(&denial));
                Cut {
                    request: id,
                    session: request.session_uid.unwrap_or_default(),
                    denial,
                }
            })
            .collect()
    }

    /// How many `User`s the cache holds, for the gateway's metrics, or `None` while the caches
    /// can't be decided from: export nothing then, so a restart doesn't read as a drop.
    /// Revocation is deletion, so a sharp drop is what a wrong namespace or a mistaken delete
    /// looks like; the chart's `L8sUsersDropped` alert watches `l8s_users` for one.
    pub fn users(&self) -> Option<usize> {
        self.current().ok().map(|()| self.inner.stores.users.len())
    }

    /// The engines the caches accept, by name, with the label of the keys each serves, for the
    /// gateway's metrics, or `None` while the caches can't be decided from.
    pub fn engine_labels(&self) -> Option<Vec<(String, Label)>> {
        self.current().ok()?;
        Some(
            self.engines(|_| true)
                .into_iter()
                .map(|(engine, _)| (engine.name, engine.label))
                .collect(),
        )
    }

    /// The engine Services of the engines the caches accept, ready or not, each with the address
    /// and port of its ready endpoint if an engine of it is ready, for the gateway to relay
    /// Lemonade's own metrics from, or `None` while the caches can't be decided from.
    pub fn engine_services(&self) -> Option<BTreeMap<String, Option<String>>> {
        self.current().ok()?;
        let mut services: BTreeMap<String, Option<String>> = BTreeMap::new();
        for deployment in self.inner.stores.deployments.state() {
            let Ok(engine) = self.engine(&deployment) else {
                continue;
            };
            let Some(service) = deployment.spec.engine_service.as_ref() else {
                continue;
            };
            let endpoint = services.entry(service.name.clone()).or_default();
            if endpoint.is_none() {
                *endpoint = self.readiness(&deployment, &engine).ok();
            }
        }
        Some(services)
    }

    /// How many sessions the cache holds, as `users` counts `User`s: `l8s_sessions`.
    pub fn sessions(&self) -> Option<usize> {
        self.current()
            .ok()
            .map(|()| self.inner.stores.sessions.len())
    }

    /// How long after `now`, by the wall clock and the monotonic one, control must act on
    /// something no watch reports: the earliest end of a session (its `expiresAt`, or its
    /// creation plus the maximum lifetime, if earlier), or a failing watch reaching
    /// `STALE_AFTER`, after `now`.
    pub(crate) fn next_deadline(&self, now: (Timestamp, Instant)) -> Option<Duration> {
        let expiry = self
            .inner
            .stores
            .sessions
            .state()
            .iter()
            .map(|s| s.spec.expires_at.0.min(self.latest(s)))
            .filter(|at| *at > now.0)
            .min()
            .map(|at| at.duration_since(now.0).unsigned_abs());
        let stale = self
            .inner
            .failing
            .lock()
            .values()
            .map(|since| *since + STALE_AFTER)
            .filter(|at| *at > now.1)
            .min()
            .map(|at| at - now.1);
        expiry.into_iter().chain(stale).min()
    }

    /// Whether a session ended, or a failing watch reached `STALE_AFTER`, after `from` and by
    /// `to`, each a time by the wall clock and by the monotonic one.
    pub(crate) fn passed(&self, from: (Timestamp, Instant), to: (Timestamp, Instant)) -> bool {
        let ended = self
            .inner
            .stores
            .sessions
            .state()
            .iter()
            .map(|s| s.spec.expires_at.0.min(self.latest(s)))
            .any(|at| from.0 < at && at <= to.0);
        let stale = self
            .inner
            .failing
            .lock()
            .values()
            .map(|since| *since + STALE_AFTER)
            .any(|at| from.1 < at && at <= to.1);
        ended || stale
    }

    /// At a deadline: signals `changes`, so the gateway's recheck cuts.
    pub(crate) fn deadline_reached(&self) {
        self.inner.cuts.send_modify(|count| *count += 1);
    }

    /// Deletes every session past its end, by UID, so one created again under the same name
    /// stays. Decisions refuse them already; this reclaims them.
    pub(crate) async fn sweep(&self) {
        let now = Timestamp::now();
        let ended: Vec<(String, Option<String>)> = self
            .inner
            .stores
            .sessions
            .state()
            .iter()
            // One already being deleted waits for a finalizer, which a DELETE won't hurry.
            .filter(|s| s.meta().deletion_timestamp.is_none())
            .filter(|s| s.spec.expires_at.0.min(self.latest(s)) <= now)
            .map(|s| (s.name_any(), s.uid()))
            .collect();
        for (name, uid) in ended {
            let only_this = DeleteParams {
                preconditions: Some(Preconditions {
                    uid,
                    resource_version: None,
                }),
                ..DeleteParams::default()
            };
            match self.inner.sessions.delete(&name, &only_this).await {
                Ok(_) => {}
                // Gone, or replaced by a session of the same name.
                Err(kube::Error::Api(status)) if status.code == 404 || status.code == 409 => {}
                // The next sweep tries again; one call and one line per sweep while it fails.
                Err(error) => {
                    tracing::event!(
                        tracing::Level::WARN,
                        { error.r#type = api_failure(&error) },
                        "deleting an expired session failed"
                    );
                    return;
                }
            }
        }
    }
}

/// One audit line, `l8s.decision` on target `audit`, written before the reply. It names
/// people and sessions by UID, never by name, and carries no content.
#[derive(Default)]
struct Audit<'a> {
    action: &'static str,
    user: Option<String>,
    session: Option<String>,
    label: Option<String>,
    request: Option<u64>,
    model: Option<&'a str>,
    deployment: Option<&'a str>,
    node: Option<&'a str>,
    tool: Option<&'a str>,
}

impl<'a> Audit<'a> {
    fn new(action: &'static str) -> Self {
        Self {
            action,
            ..Self::default()
        }
    }

    fn of(action: &'static str, holder: &Holder) -> Self {
        Self {
            user: holder.user.uid(),
            session: holder.session.uid(),
            label: Some(holder.label.to_string()),
            ..Self::new(action)
        }
    }

    /// The end of request `id`, by the UIDs it stored, whatever has become of its session.
    fn ended(action: &'static str, id: u64, ended: &'a Request) -> Self {
        Self {
            user: ended.user_uid.clone(),
            session: ended.session_uid.clone(),
            request: Some(id),
            deployment: ended.started.as_ref().map(|s| s.deployment.as_str()),
            ..Self::new(action)
        }
    }

    fn write(self, outcome: Result<(), &Denial>) {
        tracing::event!(
            target: "audit",
            tracing::Level::INFO,
            {
                event.name = "l8s.decision",
                l8s.action = self.action,
                l8s.decision = if outcome.is_ok() { "allow" } else { "forbid" },
                l8s.reason = outcome.err().map(Denial::reason),
                user.id = self.user,
                gen_ai.conversation.id = self.session,
                l8s.label = self.label,
                l8s.request = self.request,
                gen_ai.request.model = self.model,
                l8s.deployment = self.deployment,
                k8s.node.name = self.node,
                gen_ai.tool.name = self.tool,
            }
        );
    }
}

#[cfg(all(test, not(feature = "shuttle")))]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use k8s_openapi::api::core::v1::Node;
    use k8s_openapi::api::discovery::v1::EndpointSlice;
    use k8s_openapi::apimachinery::pkg::apis::meta::v1::{ObjectMeta, Time};
    use k8s_openapi::jiff::{SignedDuration, Timestamp};
    use kube::runtime::reflector::{self, store::Writer};
    use kube::runtime::watcher;
    use kube::{Api, Client, Config, Resource};
    use parking_lot::Mutex;
    use tokio::time::Instant;

    use super::{Control, STALE_AFTER, Stores};
    use crate::crd::{Model, ModelDeployment, Session, SessionSpec, User, UserSpec};
    use crate::wire::{KeyHash, Name};

    /// Control with every cache listed, alice's public session under `key`, and a ready public
    /// engine, `engine`, so a request opens and starts.
    struct Public {
        control: Control,
        sessions: Writer<Session>,
        session: Session,
        key: KeyHash,
    }

    fn public() -> Public {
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
        let client = Client::try_from(Config::new("http://127.0.0.1:1".parse().unwrap())).unwrap();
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
        let alice = User {
            metadata: meta("alice"),
            spec: UserSpec {
                clearance: Vec::new(),
            },
        };
        let key = KeyHash([7; 32]);
        let session = Session {
            metadata: ObjectMeta {
                creation_timestamp: Some(Time(Timestamp::now())),
                owner_references: alice.owner_ref(&()).map(|owner| vec![owner]),
                ..meta(&String::from(key))
            },
            spec: SessionSpec {
                label: Vec::new(),
                expires_at: Time(Timestamp::now() + SignedDuration::from_mins(30)),
            },
        };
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
        users_writer.apply_watcher_event(&watcher::Event::Apply(alice));
        sessions_writer.apply_watcher_event(&watcher::Event::Apply(session.clone()));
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

        let usable = control.open_request(&key, None).unwrap().request;
        control
            .dispatch(&key, usable, &Name::new("engine").unwrap())
            .unwrap();
        control.complete_request(&key, usable).unwrap();
        Public {
            control,
            sessions: sessions_writer,
            session,
            key,
        }
    }

    /// The log lines written through it, in tracing's text format.
    #[derive(Clone, Default)]
    struct Lines(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Lines {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn no_request_is_recorded_for_a_session_a_recheck_has_already_passed() {
        let Public {
            control,
            mut sessions,
            session,
            key,
        } = public();

        // As a recheck holds the requests, a request arrives and its session is deleted; the
        // recheck has passed it by the time the request could be recorded.
        let rechecking = control.inner.requests.lock();
        let arriving = std::thread::spawn({
            let control = control.clone();
            move || control.open_request(&key, None)
        });
        std::thread::sleep(Duration::from_millis(100));
        sessions.apply_watcher_event(&watcher::Event::Delete(session));
        drop(rechecking);

        assert!(arriving.join().unwrap().is_err());
        assert!(control.inner.requests.lock().open.is_empty());
    }

    #[tokio::test]
    async fn no_work_is_granted_to_a_session_that_expired_while_dispatch_waited() {
        let Public {
            control,
            mut sessions,
            mut session,
            key,
        } = public();
        let request = control.open_request(&key, None).unwrap().request;

        // As a recheck holds the requests, dispatch arrives and the session expires.
        let rechecking = control.inner.requests.lock();
        let lines = Lines::default();
        let dispatching = std::thread::spawn({
            let (control, lines) = (control.clone(), lines.clone());
            move || {
                let log = tracing_subscriber::fmt()
                    .with_writer(move || lines.clone())
                    .finish();
                tracing::subscriber::with_default(log, || {
                    control.dispatch(&key, request, &Name::new("engine").unwrap())
                })
            }
        });
        std::thread::sleep(Duration::from_millis(100));
        session.spec.expires_at = Time(Timestamp::now() - SignedDuration::from_secs(1));
        sessions.apply_watcher_event(&watcher::Event::Apply(session));
        drop(rechecking);

        assert!(dispatching.join().unwrap().is_err());
        assert!(
            control.inner.requests.lock().open[&request]
                .started
                .is_none()
        );
        let log = String::from_utf8(lines.0.lock().clone()).unwrap();
        assert!(!log.contains("granted"), "{log}");
    }

    #[tokio::test(start_paused = true)]
    async fn control_wakes_for_the_next_expiry_and_for_a_watch_reaching_stale_after() {
        let (sessions, mut sessions_writer) = reflector::store();
        let client = Client::try_from(Config::new("http://127.0.0.1:1".parse().unwrap())).unwrap();
        let control = Control::new(
            Stores {
                users: reflector::store().0,
                sessions,
                models: reflector::store().0,
                deployments: reflector::store().0,
                nodes: reflector::store().0,
                endpoint_slices: reflector::store().0,
                tools: reflector::store().0,
            },
            Api::namespaced(client, "lemonade"),
            "lemonade",
            Duration::from_secs(3600),
        );
        assert_eq!(
            control.next_deadline((Timestamp::now(), Instant::now())),
            None
        );

        sessions_writer.apply_watcher_event(&watcher::Event::Apply(Session {
            metadata: ObjectMeta {
                name: Some("key".to_owned()),
                namespace: Some("lemonade".to_owned()),
                ..ObjectMeta::default()
            },
            spec: SessionSpec {
                label: Vec::new(),
                expires_at: Time(Timestamp::now() + SignedDuration::from_mins(10)),
            },
        }));
        let expiry = control
            .next_deadline((Timestamp::now(), Instant::now()))
            .unwrap();
        assert!(expiry > Duration::from_secs(590) && expiry <= Duration::from_secs(600));

        sessions_writer.apply_watcher_event(&watcher::Event::Apply(Session {
            metadata: ObjectMeta {
                name: Some("key".to_owned()),
                namespace: Some("lemonade".to_owned()),
                creation_timestamp: Some(Time(Timestamp::now() - SignedDuration::from_mins(55))),
                ..ObjectMeta::default()
            },
            spec: SessionSpec {
                label: Vec::new(),
                expires_at: Time(Timestamp::now() + SignedDuration::from_hours(2)),
            },
        }));
        let capped = control
            .next_deadline((Timestamp::now(), Instant::now()))
            .unwrap();
        assert!(
            capped > Duration::from_secs(290) && capped <= Duration::from_secs(300),
            "a session ends at its creation plus the maximum, if that's before its expiry"
        );

        control.observe::<User>(&Err(watcher::Error::NoResourceVersion));
        assert_eq!(
            control.next_deadline((Timestamp::now(), Instant::now())),
            Some(STALE_AFTER)
        );
        tokio::time::advance(STALE_AFTER).await;
        assert!(
            control
                .next_deadline((Timestamp::now(), Instant::now()))
                .unwrap()
                > STALE_AFTER,
            "a watch already past STALE_AFTER sets no deadline"
        );

        // What a wake-up acts on, whatever woke it: deadlines between the last one and now.
        let wall = Timestamp::now();
        let failed = Instant::now() - STALE_AFTER;
        let four = wall + SignedDuration::from_mins(4);
        let six = wall + SignedDuration::from_mins(6);
        assert!(!control.passed((wall, failed), (four, failed)));
        assert!(control.passed((wall, failed), (six, failed)));
        assert!(control.passed((wall, failed), (wall, failed + STALE_AFTER)));
        assert!(!control.passed(
            (wall, failed + STALE_AFTER),
            (wall, failed + STALE_AFTER * 2)
        ));
    }
}

#[cfg(all(test, feature = "shuttle"))]
mod schedules;
