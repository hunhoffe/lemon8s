//! l8s on a real API server; ignored by default. Run with
//!
//!     L8S_KUBECONFIG=<a test cluster's kubeconfig> cargo test -p cli --test kube -- --ignored

use std::fs;
use std::process::Command;
use std::time::Duration;

use control::crd;
use k8s_openapi::api::core::v1::{Namespace, Service};
use k8s_openapi::api::rbac::v1::{ClusterRole, ClusterRoleBinding};
use k8s_openapi::apiextensions_apiserver::pkg::apis::apiextensions::v1::CustomResourceDefinition;
use kube::api::{DeleteParams, Patch, PatchParams};
use kube::config::{KubeConfigOptions, Kubeconfig};
use kube::runtime::wait::{await_condition, conditions};
use kube::{Api, Client, Config, ResourceExt};
use serde_json::{Value, json};

const READER: &str = "l8s-cli-test-reader";

#[tokio::test(flavor = "current_thread")]
#[ignore = "needs a test cluster in L8S_KUBECONFIG"]
async fn status_reports_a_refused_list_instead_of_no_engines() {
    let path = std::env::var("L8S_KUBECONFIG")
        .expect("set L8S_KUBECONFIG to the test cluster's kubeconfig");
    let config = Config::from_custom_kubeconfig(
        Kubeconfig::read_from(&path).unwrap(),
        &KubeConfigOptions::default(),
    )
    .await
    .unwrap();
    let client = Client::try_from(config).unwrap();
    let apply = PatchParams::apply("l8s-cli-test").force();
    let crds = Api::<CustomResourceDefinition>::all(client.clone());
    for definition in crd::definitions() {
        let name = definition.name_any();
        crds.patch(&name, &apply, &Patch::Apply(definition))
            .await
            .unwrap();
        let established = await_condition(crds.clone(), &name, conditions::is_crd_established());
        tokio::time::timeout(Duration::from_secs(30), established)
            .await
            .unwrap()
            .unwrap();
    }
    let namespace = format!("l8s-cli-test-{}", std::process::id());
    let namespaces = Api::<Namespace>::all(client.clone());
    namespaces
        .patch(
            &namespace,
            &apply,
            &Patch::Apply(
                json!({"apiVersion": "v1", "kind": "Namespace", "metadata": {"name": namespace}}),
            ),
        )
        .await
        .unwrap();
    // Everything status reads but Lemonnetes's own kinds.
    let roles = Api::<ClusterRole>::all(client.clone());
    roles
        .patch(
            READER,
            &apply,
            &Patch::Apply(json!({
                "apiVersion": "rbac.authorization.k8s.io/v1", "kind": "ClusterRole",
                "metadata": {"name": READER},
                "rules": [
                    {"apiGroups": [""], "resources": ["nodes", "pods"], "verbs": ["get", "list"]},
                    {"apiGroups": ["apps"], "resources": ["deployments"], "verbs": ["get", "list"]},
                    {"apiGroups": ["batch"], "resources": ["jobs"], "verbs": ["get", "list"]}
                ]
            })),
        )
        .await
        .unwrap();
    let bindings = Api::<ClusterRoleBinding>::all(client.clone());
    bindings
        .patch(
            READER,
            &apply,
            &Patch::Apply(json!({
                "apiVersion": "rbac.authorization.k8s.io/v1", "kind": "ClusterRoleBinding",
                "metadata": {"name": READER},
                "roleRef": {"apiGroup": "rbac.authorization.k8s.io", "kind": "ClusterRole", "name": READER},
                "subjects": [{"apiGroup": "rbac.authorization.k8s.io", "kind": "User", "name": READER}]
            })),
        )
        .await
        .unwrap();

    let mut kubeconfig: Value =
        serde_saphyr::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    for user in kubeconfig["users"].as_array_mut().unwrap() {
        user["user"]["as"] = json!(READER);
    }
    let reader = std::env::temp_dir().join(format!("{namespace}.json"));
    fs::write(&reader, kubeconfig.to_string()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_l8s"))
        .args(["status", "-n", &namespace])
        .env("L8S_KUBECONFIG", &reader)
        .env("XDG_CONFIG_HOME", std::env::temp_dir().join(&namespace))
        .output()
        .unwrap();
    fs::remove_file(&reader).unwrap();
    bindings
        .delete(READER, &DeleteParams::default())
        .await
        .unwrap();
    roles
        .delete(READER, &DeleteParams::default())
        .await
        .unwrap();
    namespaces
        .delete(&namespace, &DeleteParams::default())
        .await
        .unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(
        stderr.starts_with("l8s: listing Models: ") && stderr.contains("forbidden"),
        "{stderr}"
    );
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "needs a test cluster in L8S_KUBECONFIG"]
async fn env_and_forward_agree_on_the_service_s_port() {
    let path = std::env::var("L8S_KUBECONFIG")
        .expect("set L8S_KUBECONFIG to the test cluster's kubeconfig");
    let config = Config::from_custom_kubeconfig(
        Kubeconfig::read_from(&path).unwrap(),
        &KubeConfigOptions::default(),
    )
    .await
    .unwrap();
    let client = Client::try_from(config).unwrap();
    let apply = PatchParams::apply("l8s-cli-test").force();
    let namespace = format!("l8s-cli-port-{}", std::process::id());
    let namespaces = Api::<Namespace>::all(client.clone());
    namespaces
        .patch(
            &namespace,
            &apply,
            &Patch::Apply(
                json!({"apiVersion": "v1", "kind": "Namespace", "metadata": {"name": namespace}}),
            ),
        )
        .await
        .unwrap();
    Api::<Service>::namespaced(client, &namespace)
        .patch(
            "lemonade",
            &apply,
            &Patch::Apply(json!({
                "apiVersion": "v1", "kind": "Service", "metadata": {"name": "lemonade"},
                "spec": {"type": "ClusterIP", "ports": [{"name": "https", "port": 13310}]}
            })),
        )
        .await
        .unwrap();
    let l8s = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_l8s"))
            .args(args)
            .args(["-n", &namespace, "--dry-run"])
            .env("L8S_KUBECONFIG", &path)
            .env("XDG_CONFIG_HOME", std::env::temp_dir().join(&namespace))
            .output()
            .unwrap()
    };
    let env = l8s(&["env", "--shell", "sh", "--ca", "ca.pem"]);
    let forward = l8s(&["forward"]);
    namespaces
        .delete(&namespace, &DeleteParams::default())
        .await
        .unwrap();

    assert!(
        String::from_utf8_lossy(&env.stdout)
            .contains("export OPENAI_BASE_URL='https://localhost:13310/v1'"),
        "{}",
        String::from_utf8_lossy(&env.stderr)
    );
    assert!(
        String::from_utf8_lossy(&forward.stdout)
            .starts_with("would forward https://localhost:13310 "),
        "{}",
        String::from_utf8_lossy(&forward.stderr)
    );
}
