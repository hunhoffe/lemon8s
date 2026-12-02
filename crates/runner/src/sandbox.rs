//! One sandbox per call: claimed from agent-sandbox's warm pool, which hands each claim a pod no
//! call has used; run once through the API server's exec; deleted.

use std::time::Duration;

use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use k8s_openapi::api::core::v1::Pod;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::Status;
use kube::api::{ApiResource, AttachParams, DeleteParams, DynamicObject, PostParams};
use kube::core::GroupVersionKind;
use kube::runtime::wait::await_condition;
use kube::{Api, Client, ResourceExt};
use policy::CallerKind;
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

/// How long a sandbox may take to start.
const START_TIMEOUT: Duration = Duration::from_secs(60);
/// The longest a program may run: with its sandbox's start and a margin for the claim and the
/// answer, a call ends before the gateway and agentgateway stop waiting for it.
pub const MAX_RUN: Duration = Duration::from_secs(480);
const _: () = assert!(
    START_TIMEOUT.as_secs() + MAX_RUN.as_secs() + 60 <= policy::TOOL_ANSWER_TIMEOUT.as_secs()
);
/// How long past its run a claim lives if the runner stops before deleting it: agent-sandbox
/// deletes it then.
const CLAIM_MARGIN: Duration = Duration::from_secs(60);
/// The bytes kept of each of stdout and stderr; the rest is read and counted.
pub const MAX_OUTPUT: usize = 64 << 10;
/// The annotation of a Sandbox whose pod came from a warm pool, naming the pod.
const POD_NAME: &str = "agents.x-k8s.io/pod-name";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Python,
    Shell,
}

impl Language {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "python" => Some(Self::Python),
            "shell" => Some(Self::Shell),
            _ => None,
        }
    }

    /// The command that runs a program read from stdin.
    fn command(self) -> [&'static str; 2] {
        match self {
            Self::Python => ["python3", "-"],
            Self::Shell => ["sh", "-s"],
        }
    }
}

/// One stream's output: its first `MAX_OUTPUT` bytes, and how many there were.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Output {
    pub kept: Vec<u8>,
    pub total: usize,
}

impl Output {
    async fn read(mut from: impl AsyncRead + Unpin) -> std::io::Result<Self> {
        let mut output = Self::default();
        let mut chunk = vec![0u8; 8192];
        loop {
            let n = from.read(&mut chunk).await?;
            if n == 0 {
                return Ok(output);
            }
            let room = MAX_OUTPUT.saturating_sub(output.kept.len()).min(n);
            output
                .kept
                .extend_from_slice(chunk.get(..room).unwrap_or_default());
            output.total = output.total.saturating_add(n);
        }
    }
}

/// What one run did.
#[derive(Debug)]
pub struct Ran {
    /// The program's exit code; none if it ran out of time.
    pub exit_code: Option<i32>,
    pub stdout: Output,
    pub stderr: Output,
    /// From the claim until the sandbox's pod was ready.
    pub started_in: Duration,
}

/// Why a call ran nothing, said without the program or its output.
#[derive(Debug)]
pub struct Failed(pub String);

pub struct Sandboxes {
    claims: Api<DynamicObject>,
    backing: Api<DynamicObject>,
    pods: Api<Pod>,
    pool: String,
    limit: Duration,
}

/// The exit code a finished exec's status reports.
fn exit_code(status: &Status) -> Option<i32> {
    if status.status.as_deref() == Some("Success") {
        return Some(0);
    }
    status
        .details
        .as_ref()?
        .causes
        .iter()
        .flatten()
        .find(|c| c.reason.as_deref() == Some("ExitCode"))?
        .message
        .as_deref()?
        .parse()
        .ok()
}

impl Sandboxes {
    /// Sandboxes in `namespace`, claimed from warm pool `pool`, each running for at most `limit`.
    pub fn new(client: Client, namespace: &str, pool: String, limit: Duration) -> Self {
        let resource = |kind: &str| {
            ApiResource::from_gvk(&GroupVersionKind::gvk(
                if kind == "Sandbox" {
                    "agents.x-k8s.io"
                } else {
                    "extensions.agents.x-k8s.io"
                },
                "v1beta1",
                kind,
            ))
        };
        Self {
            claims: Api::namespaced_with(client.clone(), namespace, &resource("SandboxClaim")),
            backing: Api::namespaced_with(client.clone(), namespace, &resource("Sandbox")),
            pods: Api::namespaced(client, namespace),
            pool,
            limit,
        }
    }

    /// Runs `code` in a sandbox of its own, then deletes the sandbox, whatever happened: when the
    /// run ends, when `cancelled` fires, or when the call is dropped.
    pub async fn run(
        &self,
        language: Language,
        code: &str,
        caller: CallerKind,
        cancelled: &CancellationToken,
    ) -> Result<Ran, Failed> {
        let mut suffix = [0u8; 8];
        SystemRandom::new()
            .fill(&mut suffix)
            .map_err(|_| Failed("no randomness for a sandbox's name".to_owned()))?;
        let name = format!("run-{}", hex::encode(suffix));
        let shutdown = k8s_openapi::jiff::Timestamp::now()
            .checked_add(self.limit + START_TIMEOUT + CLAIM_MARGIN)
            .map_err(|_| Failed("the clock is out of range".to_owned()))?;
        let claim: DynamicObject = serde_json::from_value(json!({
            "apiVersion": "extensions.agents.x-k8s.io/v1beta1",
            "kind": "SandboxClaim",
            "metadata": {"name": name, "labels": {"app.kubernetes.io/managed-by": "l8s-code-runner"}},
            "spec": {
                "warmPoolRef": {"name": self.pool},
                "additionalPodMetadata": {"labels": {CallerKind::LABEL: caller.as_str()}},
                "lifecycle": {"shutdownTime": shutdown.to_string(), "shutdownPolicy": "Delete"},
            },
        }))
        .map_err(|_| Failed("a claim didn't build".to_owned()))?;
        let claimed = Instant::now();
        self.claims
            .create(&PostParams::default(), &claim)
            .await
            .map_err(|e| Failed(format!("claiming a sandbox failed: {}", api_failure(&e))))?;
        let mut claim = Claim {
            claims: self.claims.clone(),
            name,
        };
        let ran = tokio::select! {
            ran = Box::pin(self.run_claimed(&claim.name, claimed, language, code)) => ran,
            () = cancelled.cancelled() => Err(Failed("the call was cancelled".to_owned())),
        };
        claim.delete().await;
        ran
    }

    /// The pod of claim `name`'s sandbox, once it's ready.
    async fn ready_pod(&self, name: &str) -> Result<String, Failed> {
        let ready = |claim: Option<&DynamicObject>| {
            claim
                .and_then(|c| c.data.pointer("/status/conditions"))
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .any(|c| c["type"] == "Ready" && c["status"] == "True")
        };
        let Ok(waited) = tokio::time::timeout(
            START_TIMEOUT,
            await_condition(self.claims.clone(), name, ready),
        )
        .await
        else {
            // agent-sandbox says why in the claim's Ready condition, such as a label it refuses.
            let why = self.claims.get(name).await.ok().and_then(|claim| {
                claim
                    .data
                    .pointer("/status/conditions")?
                    .as_array()?
                    .iter()
                    .find(|c| c["type"] == "Ready")?
                    .get("message")?
                    .as_str()
                    .map(str::to_owned)
            });
            return Err(Failed(format!(
                "the sandbox didn't start in time: {}",
                why.unwrap_or_else(|| "agent-sandbox gave no reason".to_owned())
            )));
        };
        let claim = waited
            .map_err(|_| Failed("watching the sandbox's start failed".to_owned()))?
            .ok_or_else(|| Failed("the sandbox's claim went away".to_owned()))?;
        let sandbox = claim
            .data
            .pointer("/status/sandbox/name")
            .and_then(Value::as_str)
            .ok_or_else(|| Failed("the claim names no sandbox".to_owned()))?;
        let sandbox = self
            .backing
            .get(sandbox)
            .await
            .map_err(|e| Failed(format!("reading the sandbox failed: {}", api_failure(&e))))?;
        let pod = sandbox
            .annotations()
            .get(POD_NAME)
            .cloned()
            .unwrap_or_else(|| sandbox.name_any());
        Ok(pod)
    }

    async fn run_claimed(
        &self,
        name: &str,
        claimed: Instant,
        language: Language,
        code: &str,
    ) -> Result<Ran, Failed> {
        let pod = self.ready_pod(name).await?;
        let started_in = claimed.elapsed();
        let mut process = self
            .pods
            .exec(
                &pod,
                language.command(),
                &AttachParams::default()
                    .stdin(true)
                    .stdout(true)
                    .stderr(true),
            )
            .await
            .map_err(|e| Failed(format!("starting the program failed: {}", api_failure(&e))))?;
        let (Some(mut stdin), Some(stdout), Some(stderr), Some(status)) = (
            process.stdin(),
            process.stdout(),
            process.stderr(),
            process.take_status(),
        ) else {
            return Err(Failed("the program's streams didn't open".to_owned()));
        };
        let program = code.as_bytes().to_vec();
        let ran = async move {
            // The program reads its code to the end before it runs, so the write can't wait on it.
            let (written, stdout, stderr, status) = tokio::join!(
                async move {
                    stdin.write_all(&program).await?;
                    stdin.shutdown().await
                },
                Output::read(stdout),
                Output::read(stderr),
                status,
            );
            written
                .and(stdout)
                .and_then(|out| Ok((out, stderr?, status)))
        };
        match tokio::time::timeout(self.limit, ran).await {
            Ok(Ok((stdout, stderr, status))) => Ok(Ran {
                exit_code: status.as_ref().and_then(exit_code),
                stdout,
                stderr,
                started_in,
            }),
            Ok(Err(_)) => Err(Failed("the program's streams broke".to_owned())),
            Err(_) => Ok(Ran {
                exit_code: None,
                stdout: Output::default(),
                stderr: Output::default(),
                started_in,
            }),
        }
    }
}

/// A claimed sandbox, deleted by `delete`, or else when it's dropped, as a call is when its client
/// goes away.
struct Claim {
    claims: Api<DynamicObject>,
    name: String,
}

impl Claim {
    async fn delete(&mut self) {
        let name = std::mem::take(&mut self.name);
        if let Err(error) = self.claims.delete(&name, &DeleteParams::default()).await {
            tracing::warn!(
                claim = name,
                error = api_failure(&error),
                "deleting a sandbox failed; agent-sandbox deletes it at its shutdown time"
            );
        }
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        if self.name.is_empty() {
            return;
        }
        let mut dropped = Claim {
            claims: self.claims.clone(),
            name: std::mem::take(&mut self.name),
        };
        tokio::spawn(async move { dropped.delete().await });
    }
}

/// A failed call to the API server, without its message, which can name the program.
fn api_failure(error: &kube::Error) -> String {
    match error {
        kube::Error::Api(status) => format!("{} {}", status.code, status.reason),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use k8s_openapi::apimachinery::pkg::apis::meta::v1::{StatusCause, StatusDetails};

    use super::*;

    #[tokio::test]
    async fn output_keeps_its_first_bytes_and_counts_the_rest() {
        let long = vec![b'x'; MAX_OUTPUT + 10];
        let output = Output::read(long.as_slice()).await.unwrap();
        assert_eq!(output.kept.len(), MAX_OUTPUT);
        assert_eq!(output.total, MAX_OUTPUT + 10);
        let short = Output::read(&b"hello\n"[..]).await.unwrap();
        assert_eq!((short.kept.as_slice(), short.total), (&b"hello\n"[..], 6));
    }

    #[test]
    fn an_exec_status_gives_the_programs_exit_code() {
        let failed = Status {
            status: Some("Failure".to_owned()),
            reason: Some("NonZeroExitCode".to_owned()),
            details: Some(StatusDetails {
                causes: Some(vec![StatusCause {
                    reason: Some("ExitCode".to_owned()),
                    message: Some("3".to_owned()),
                    ..StatusCause::default()
                }]),
                ..StatusDetails::default()
            }),
            ..Status::default()
        };
        assert_eq!(exit_code(&failed), Some(3));
        let succeeded = Status {
            status: Some("Success".to_owned()),
            ..Status::default()
        };
        assert_eq!(exit_code(&succeeded), Some(0));
        assert_eq!(exit_code(&Status::default()), None);
    }

    #[test]
    fn languages_are_python_and_shell_read_from_stdin() {
        assert_eq!(
            Language::parse("python").map(Language::command),
            Some(["python3", "-"])
        );
        assert_eq!(
            Language::parse("shell").map(Language::command),
            Some(["sh", "-s"])
        );
        assert_eq!(Language::parse("node"), None);
    }
}
