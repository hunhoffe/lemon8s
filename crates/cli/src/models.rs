//! `l8s models`: the chart's catalog, the release's declared models, and Lemonade's loaded ones.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

use control::crd::{Model, ModelDeployment};
use k8s_openapi::api::core::v1::Pod;
use kube::Api;
use kube::api::{AttachParams, ListParams};
use serde::Deserialize;
use serde_json::Value;
use tokio::io::AsyncWriteExt;

use crate::config::Settings;
use crate::install::{helm, is_local};
use crate::people::table;
use crate::plan::{Kube, Plan, Step};

#[derive(Deserialize)]
struct Catalog {
    models: Vec<Named>,
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

fn chart(settings: &Settings) -> Result<&str, String> {
    settings.chart.as_deref().ok_or_else(|| {
        "name the chart with --chart, as l8s install did, or install with l8s install first"
            .to_owned()
    })
}

/// Runs helm and returns what it printed.
fn helm_output(settings: &Settings, args: &[&str]) -> Result<String, String> {
    let run = helm(settings, args.iter().copied(), &settings.namespace);
    let (program, rest) = run.argv.split_first().ok_or("no helm")?;
    let output = Command::new(program)
        .args(rest)
        .output()
        .map_err(|e| format!("{program}: {e}; install Helm, or set L8S_HELM"))?;
    if output.status.success() {
        String::from_utf8(output.stdout).map_err(|e| e.to_string())
    } else {
        Err(format!(
            "{run} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

/// The names in the chart's catalog.
fn catalog(settings: &Settings) -> Result<Vec<String>, String> {
    let chart = chart(settings)?;
    let path = if is_local(chart) {
        Path::new(chart).join("catalog.yaml")
    } else {
        let dir = settings.dirs.cache.join("chart");
        if dir.exists() {
            fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let dir_text = dir.display().to_string();
        let mut args = vec!["pull", chart, "--untar", "--untardir", &dir_text];
        if let Some(version) = &settings.chart_version {
            args.extend(["--version", version]);
        }
        helm_output(settings, &args)?;
        dir.join("lemonnetes/catalog.yaml")
    };
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let catalog: Catalog =
        serde_saphyr::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(catalog.models.into_iter().map(|m| m.name).collect())
}

/// The release's own `models`, each a catalog name or a full entry.
fn declared(settings: &Settings) -> Result<Vec<Value>, String> {
    let json = helm_output(
        settings,
        &["get", "values", &settings.release, "--output", "json"],
    )?;
    let values: Value = serde_json::from_str(&json).map_err(|e| e.to_string())?;
    Ok(values
        .get("models")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default())
}

fn name_of(model: &Value) -> Option<&str> {
    model
        .as_str()
        .or_else(|| model.get("name").and_then(Value::as_str))
}

pub async fn list(settings: &Settings) -> Result<String, String> {
    let mut names = catalog(settings)?;
    let declared = declared(settings)?;
    let declared: Vec<&str> = declared.iter().filter_map(name_of).collect();
    for name in &declared {
        if !names.iter().any(|n| n == name) {
            names.push((*name).to_owned());
        }
    }
    let client = settings.client(false).await?;
    let served: BTreeMap<String, String> =
        Api::<Model>::namespaced(client.clone(), &settings.namespace)
            .list(&ListParams::default())
            .await
            .into_iter()
            .flatten()
            .filter_map(|m| Some((m.metadata.name?, m.spec.name)))
            .collect();
    let mut engines: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for engine in Api::<ModelDeployment>::namespaced(client, &settings.namespace)
        .list(&ListParams::default())
        .await
        .into_iter()
        .flatten()
    {
        let Some(name) = served.get(&engine.spec.model) else {
            continue;
        };
        let count = engines.entry(name.clone()).or_default();
        count.1 += 1;
        if crate::status::condition(engine.status.as_ref(), "Ready").is_ok() {
            count.0 += 1;
        }
    }
    let mut rows = vec![["NAME", "DECLARED", "ENGINES"].map(str::to_owned)];
    for name in names {
        let engines = engines.get(&name).map_or(String::new(), |(ready, all)| {
            format!("{ready} of {all} ready")
        });
        let declared = if declared.contains(&name.as_str()) {
            "yes"
        } else {
            ""
        };
        rows.push([name, declared.to_owned(), engines]);
    }
    Ok(table(&rows))
}

/// Adds `names` to the release's models, keeping the ones it has, and upgrades it: a Job
/// downloads the new ones while Lemonade is stopped.
pub fn add(settings: &Settings, current: &[Value], names: &[String]) -> Result<Plan, String> {
    let chart = chart(settings)?.to_owned();
    let mut models = current.to_vec();
    for name in names {
        if !current.iter().any(|m| name_of(m) == Some(name)) {
            models.push(Value::String(name.clone()));
        }
    }
    let mut args = vec!["upgrade".to_owned(), settings.release.clone(), chart];
    if let Some(version) = &settings.chart_version {
        args.extend(["--version".to_owned(), version.clone()]);
    }
    args.extend([
        "--reset-then-reuse-values".to_owned(),
        "--timeout".to_owned(),
        "30m".to_owned(),
        "--set-json".to_owned(),
        format!("models={}", Value::Array(models)),
    ]);
    Ok(Plan(vec![
        Step::Helm(helm(settings, args, &settings.namespace)),
        Step::Kube(Kube::Rollout {
            namespace: settings.namespace.clone(),
            deployment: settings.release.clone(),
        }),
    ]))
}

pub fn add_plan(settings: &Settings, names: &[String]) -> Result<Plan, String> {
    add(settings, &declared(settings)?, names)
}

/// Runs `lemonade <args>` in Lemonade's pod, with its admin key, as `kubectl exec` would.
pub async fn lemonade(settings: &Settings, args: Vec<String>, dry_run: bool) -> Result<(), String> {
    if dry_run {
        println!(
            "would run in Lemonade's pod in {}: lemonade {}",
            settings.namespace,
            args.join(" ")
        );
        return Ok(());
    }
    let pods: Api<Pod> = Api::namespaced(settings.client(false).await?, &settings.namespace);
    let selector = format!(
        "app.kubernetes.io/name=l8s,app.kubernetes.io/instance={},app.kubernetes.io/component=lemonade",
        settings.release
    );
    let listed = pods
        .list(
            &ListParams::default()
                .labels(&selector)
                .fields("status.phase=Running"),
        )
        .await
        .map_err(|e| format!("finding Lemonade's pod: {e}"))?;
    let pod = listed
        .items
        .first()
        .and_then(|p| p.metadata.name.clone())
        .ok_or_else(|| {
            format!(
                "Lemonade isn't running in {}; l8s status says why",
                settings.namespace
            )
        })?;
    let command: Vec<String> = std::iter::once("lemonade".to_owned()).chain(args).collect();
    let mut attached = pods
        .exec(
            &pod,
            command.clone(),
            &AttachParams::default()
                .container("lemonade")
                .stdin(false)
                .stderr(true),
        )
        .await
        .map_err(|e| format!("running {} in {pod}: {e}", command.join(" ")))?;
    let mut out = attached.stdout().ok_or("no standard output")?;
    let mut err = attached.stderr().ok_or("no standard error")?;
    let status = attached.take_status().ok_or("no exit status")?;
    let (mut stdout, mut stderr) = (tokio::io::stdout(), tokio::io::stderr());
    let (copied_out, copied_err) = tokio::join!(
        tokio::io::copy(&mut out, &mut stdout),
        tokio::io::copy(&mut err, &mut stderr)
    );
    copied_out.map_err(|e| e.to_string())?;
    copied_err.map_err(|e| e.to_string())?;
    stdout.flush().await.map_err(|e| e.to_string())?;
    match status.await {
        Some(status) if status.status.as_deref() == Some("Success") => Ok(()),
        Some(status) => Err(status
            .message
            .unwrap_or_else(|| format!("{} failed", command.join(" ")))),
        None => Err(format!("{} ended without a status", command.join(" "))),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::config::{Dirs, File, Flags};
    use crate::plan::golden;

    #[test]
    fn add_keeps_the_release_s_models_and_appends_the_new_ones() {
        let settings = Settings::resolve(
            Flags {
                chart: Some("deploy/chart/lemonnetes".to_owned()),
                ..Flags::default()
            },
            File::default(),
            Dirs {
                config: PathBuf::from("/home/ana/.config/l8s"),
                cache: PathBuf::from("/home/ana/.cache/l8s"),
            },
        );
        let current = [
            Value::String("Qwen3-4B-Instruct-2507".to_owned()),
            serde_json::json!({"name": "Qwen3-0.6B", "recipe": "llamacpp"}),
        ];
        let names = ["Qwen3-0.6B", "Qwen3-30B-A3B-Instruct-2507"].map(str::to_owned);
        golden("models-add", &add(&settings, &current, &names).unwrap());
    }

    #[test]
    fn the_repository_s_catalog_parses() {
        let chart = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy/chart/lemonnetes");
        let settings = Settings::resolve(
            Flags {
                chart: Some(chart.display().to_string()),
                ..Flags::default()
            },
            File::default(),
            Dirs {
                config: PathBuf::new(),
                cache: PathBuf::new(),
            },
        );
        let names = catalog(&settings).unwrap();
        assert!(
            names.iter().any(|n| n == "Qwen3-4B-Instruct-2507"),
            "{names:?}"
        );
    }
}
