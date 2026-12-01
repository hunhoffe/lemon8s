//! `lemon8s`, for operators in the `lemon8s:operators` group: issue and close people's keys under
//! your own kubeconfig, and print the custom resource definitions.

#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::todo,
        clippy::unimplemented,
        clippy::dbg_macro,
        clippy::indexing_slicing
    )
)]

use std::process::ExitCode;

use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use clap::{Parser, Subcommand};
use control::KeyHash;
use control::crd::{Session, SessionSpec, User, definitions};
use jiff::{SignedDuration, Span, SpanRelativeTo, Timestamp};
use k8s_openapi::api::apps::v1::Deployment;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::Time;
use kube::api::{DeleteParams, ListParams, ObjectMeta, PostParams};
use kube::{Api, Client, Resource};

/// Taken off each requested lifetime, so a key the API server's clock sees as slightly longer
/// still fits the install's maximum.
const CLOCK_SKEW_MARGIN: SignedDuration = SignedDuration::from_mins(5);
/// The gateway's setting for the longest a key works, which the chart sets from
/// `sessions.maxLifetimeDays`.
const MAX_DAYS: &str = "LEMON8S_MAX_SESSION_DAYS";

#[derive(Parser)]
#[command(
    name = "lemon8s",
    version,
    about = "Issue and close people's keys to a lemon8s install"
)]
struct Cli {
    /// The install's namespace; your kubeconfig's by default.
    #[arg(long, short = 'n', global = true)]
    namespace: Option<String>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Issue or close keys; `kubectl get sessions` lists them.
    #[command(subcommand)]
    Session(SessionCommand),
    /// Print the custom resource definitions, to apply with kubectl.
    Crds,
}

#[derive(Subcommand)]
enum SessionCommand {
    /// Issue a key to a User, and print it once: lemon8s keeps only its SHA-256.
    Create {
        /// The User's name.
        #[arg(long)]
        user: String,
        /// The tags the key's conversations hold, comma-separated, within the User's clearance.
        /// None: public.
        #[arg(long, value_delimiter = ',')]
        label: Vec<String>,
        /// How long the key works, such as 8h or 30d, up to the install's maximum.
        #[arg(long, default_value = "30d", value_parser = lifetime)]
        expires: SignedDuration,
    },
    /// Close a key: give its session's name from `kubectl get sessions`, or the key on standard
    /// input, never as an argument.
    Close {
        /// The session's name, the key's SHA-256 in hex.
        session: Option<String>,
    },
}

/// A positive lifetime such as `90m`, `8h`, or `30d`, a day being 24 hours.
fn lifetime(text: &str) -> Result<SignedDuration, String> {
    let duration = text
        .parse::<Span>()
        .and_then(|span| span.to_duration(SpanRelativeTo::days_are_24_hours()))
        .map_err(|e| format!("{text}: {e}"))?;
    if duration <= CLOCK_SKEW_MARGIN {
        return Err(format!(
            "{text}: a key must last longer than the {CLOCK_SKEW_MARGIN:#} kept for clock skew"
        ));
    }
    Ok(duration)
}

fn is_session_name(given: &str) -> bool {
    given.len() == 64
        && given
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn new_key() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "the system's random source failed".to_owned())?;
    Ok(format!("l8s-{}", hex::encode(bytes)))
}

/// The longest a key in `namespace` may last, in days, as its gateway's Deployment sets it.
async fn max_days(client: Client, namespace: &str) -> Result<i64, String> {
    let gateways: Api<Deployment> = Api::namespaced(client, namespace);
    let listed = gateways
        .list(
            &ListParams::default()
                .labels("app.kubernetes.io/name=lemon8s,app.kubernetes.io/component=gateway"),
        )
        .await
        .map_err(|e| format!("finding the gateway in {namespace}: {e}"))?;
    let [gateway] = listed.items.as_slice() else {
        return Err(format!(
            "{namespace} has {} lemon8s gateways, not one",
            listed.items.len()
        ));
    };
    // k8s-openapi's Deployment always has a spec; its pod template's spec is optional.
    let pod = gateway
        .spec
        .template
        .spec
        .as_ref()
        .ok_or_else(|| format!("the gateway in {namespace} has no pod spec"))?;
    pod.containers
        .iter()
        .flat_map(|c| c.env.iter().flatten())
        .find(|e| e.name == MAX_DAYS)
        .and_then(|e| e.value.as_deref()?.parse().ok())
        .ok_or_else(|| format!("the gateway in {namespace} doesn't set {MAX_DAYS}"))
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("lemon8s: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run(cli: Cli) -> Result<(), String> {
    let Command::Session(command) = cli.command else {
        for definition in definitions() {
            let json = serde_json::to_string_pretty(&definition).map_err(|e| e.to_string())?;
            println!("---\n{json}");
        }
        return Ok(());
    };
    let config = kube::Config::infer().await.map_err(|e| e.to_string())?;
    let namespace = cli
        .namespace
        .unwrap_or_else(|| config.default_namespace.clone());
    let client = Client::try_from(config).map_err(|e| e.to_string())?;
    let sessions: Api<Session> = Api::namespaced(client.clone(), &namespace);
    match command {
        SessionCommand::Create {
            user,
            label,
            expires,
        } => {
            let max_days = max_days(client.clone(), &namespace).await?;
            if expires > SignedDuration::from_hours(max_days.saturating_mul(24)) {
                return Err(format!(
                    "keys in {namespace} last at most {max_days} days (sessions.maxLifetimeDays)"
                ));
            }
            let users: Api<User> = Api::namespaced(client, &namespace);
            let owner = users
                .get(&user)
                .await
                .map_err(|e| format!("User {user}: {e}"))?;
            if let Some(tag) = label.iter().find(|t| !owner.spec.clearance.contains(t)) {
                return Err(format!("{user} isn't cleared for {tag}"));
            }
            let key = new_key()?;
            let expires_at = Timestamp::now()
                .checked_add(expires - CLOCK_SKEW_MARGIN)
                .map_err(|e| e.to_string())?;
            let session = Session {
                metadata: ObjectMeta {
                    name: Some(String::from(KeyHash::of(&key))),
                    owner_references: owner.owner_ref(&()).map(|o| vec![o]),
                    ..ObjectMeta::default()
                },
                spec: SessionSpec {
                    label,
                    expires_at: Time(expires_at),
                },
            };
            sessions
                .create(&PostParams::default(), &session)
                .await
                .map_err(|e| format!("creating the session: {e}"))?;
            eprintln!("Issued a key to {user}, expiring at {expires_at}. It's shown only once:");
            println!("{key}");
        }
        SessionCommand::Close { session } => {
            let name = match session {
                Some(name) if is_session_name(&name) => name,
                Some(_) => {
                    return Err("give the session's name from kubectl get sessions, or pass the key on standard input".to_owned());
                }
                None => {
                    let key =
                        std::io::read_to_string(std::io::stdin()).map_err(|e| e.to_string())?;
                    String::from(KeyHash::of(key.trim()))
                }
            };
            sessions
                .delete(&name, &DeleteParams::default())
                .await
                .map_err(|e| format!("closing session {name}: {e}"))?;
            eprintln!("Closed session {name}.");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifetimes_are_positive_spans_longer_than_the_clock_skew_margin() {
        assert_eq!(lifetime("90m").unwrap(), SignedDuration::from_mins(90));
        assert_eq!(lifetime("8h").unwrap(), SignedDuration::from_hours(8));
        assert_eq!(lifetime("30d").unwrap(), SignedDuration::from_hours(720));
        assert_eq!(lifetime("1d 12h").unwrap(), SignedDuration::from_hours(36));
        for bad in ["", "d", "0d", "-1d", "30", "5m", "1 month"] {
            assert!(lifetime(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_key_is_long_and_random_and_a_session_name_is_a_sha256() {
        let key = new_key().unwrap();
        assert!(key.starts_with("l8s-") && key.len() == 68);
        assert_ne!(new_key().unwrap(), key);
        assert!(is_session_name(&String::from(KeyHash::of(&key))));
        assert!(!is_session_name(&key));
    }
}
