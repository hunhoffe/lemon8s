# Contributing to Lemonnetes

Thanks for your interest in Lemonnetes! It's an experimental prototype at present, and its interfaces, structure, and even goals are subject to change. We welcome community interest and discussion.

Everyone taking part must follow the [Code of Conduct](CODE_OF_CONDUCT.md). Report vulnerabilities privately, as [SECURITY.md](SECURITY.md) describes.

## Issues and pull requests

Ask questions and share ideas in an issue or on [Lemonade's Discord](https://discord.gg/5xXzkMu8Zk). Small fixes can go straight to a pull request. Anything bigger, such as a new component or dependency, starts with an issue, so the approach is agreed before you write the code.

## How we build Lemonnetes

Lemonnetes follows [Lemonade's philosophy](https://github.com/lemonade-sdk/lemonade/blob/main/docs/dev/philosophy.md). In particular, if Kubernetes, K3s, Lemonade, or a maintained upstream tool already does the job, we use it instead of writing our own. We aim for wide compatibility over a strictly optimized configuration.

Before you ask for review, check your change the way reviewers will:

- **Nothing reinvented,** as above.
- **Nothing extra:** can anything be deleted or merged with no loss?
- **Said once:** is this logic, setting, or explanation already somewhere else?
- **Safe by default:** does it widen what anyone can reach, or weaken a default?
- **Holds up on a shared cluster:** upgrades, restarts, eviction, a full disk.
- **Clear to the person using it:** someone installing for the first time, or connecting an app.

## Tests

Every pull request runs [the checks](workflows/check.yml): spelling, Markdown, and links; Python lint and format; the chart's lint, schema, and [unit tests](../deploy/chart/lemonnetes/tests), and until February 2027 its lint and render with Helm 3; the Rust crates' format, lints, and tests, control's also against a kind cluster, their licenses, advisories, and notices, and that the chart's custom resource definitions are the ones control defines; the workflows and scripts, with actionlint, shellcheck, and [zizmor](https://docs.zizmor.sh/); and Lemonade's [comment check](https://github.com/lemonade-sdk/lemonade/blob/main/tools/check_comment_slop.py) on the lines a pull request changes. The chart must render the same twice with `apiKey.existingSecret` set, as GitOps users need; without it, each render generates new keys. Among other things, zizmor refuses triggers, such as `pull_request_target`, that run with the repository's secrets on events outsiders can start. On the CPU, the end-to-end tests below and a check that the chart's NetworkPolicy keeps other pods out run on Linux in K3s, kind, k0s, minikube, RKE2, and kubeadm, each started by [cluster.sh](scripts/cluster.sh), and on Windows in [Rancher Desktop](https://rancherdesktop.io). Each job also builds the gateway and the `l8s` CLI, loads the gateway's image with [load-image.sh](scripts/load-image.sh) (for Windows, a Linux job builds the image and the Windows CLI, and the Windows job loads the image into Rancher Desktop with `nerdctl`), installs it with the engines in [gateway.yaml](../tests/e2e/gateway.yaml), for chat and Lemonade's other engines, issues keys with `l8s session create` as a member of `l8s:operators`, and runs [the gateway's tests](../tests/e2e/test_gateway.py) through it over TLS, with the certificate from cert-manager on kind and from the chart's own CA elsewhere. On K3s, the gateway is reached through K3s's built-in load balancer at the host's address, and on k0s a namespace admin installs the chart, after a cluster admin applies its cluster-scoped objects, as the playbook's second install path says, and then installs it once more without the gateway, with `--skip-crds` alone. That check removes the policy to prove other pods then get through, and restores it before the tests. A second check applies the [playbook's](../docs/playbooks/lemonade-on-kubernetes.md#collect-its-metrics) metrics NetworkPolicy as written: a pod it admits must read `/metrics`, and another pod in its namespace must stay out. Then each of these jobs runs the [agents playbook](../docs/playbooks/agents-with-coder.md)'s demo, [demo.sh](../deploy/coder/demo.sh), as a person does, but with [a small workspace](../tests/e2e/workspace) of its own in place of Claude Code's, since CI doesn't build or run Claude Code. From that workspace, with a person's key, a streamed request with a tool to the gateway's Messages API, as an agent sends it, must get its answer, and the internet and Lemonade's pod must stay out of reach. The tests marked `slow`, which download more than 1 GB, such as image generation's model, run on K3s only. A pull request can merge once the **Checks** job passes, which needs all of these. Each pull request also runs the [Release](workflows/release.yml) workflow's dry run, which builds what a release publishes and publishes nothing: the gateway's image for amd64 and arm64, the CLI for Linux, macOS, and Windows, each on amd64 and arm64, and the third-party notices. It builds each twice, on different runners, and fails unless both match byte for byte, as a release needs, and it runs each CLI on its own platform. On your first pull request, the checks start once a maintainer approves them.

Every week, and whenever `main`'s values.yaml changes, [a scan](workflows/scan.yml) checks the chart's Lemonade image with Trivy and lists its HIGH and CRITICAL vulnerabilities that have a fix on the repository's **Security** tab. The scan doesn't run on pull requests, because a fork's read-only token can't upload its results.

In K3s, the end-to-end tests run after an upgrade: the job installs the base branch's chart, downloads a model, applies the pull request's custom resource definitions, and upgrades to its chart, with the gateway, using the [playbook's](../docs/playbooks/lemonade-on-kubernetes.md#change-a-setting) command for running on the CPU only. It then installs the PodMonitor CRD and turns on the chart's PodMonitor with the playbook's command. After the tests, it rolls back, upgrades again, uninstalls, and installs again, checking that the model stays on its volume throughout and the keys stay the same until the uninstall. So a chart change must keep what an install of `main`'s chart relies on: the values `main` accepts, the selector labels, the PersistentVolumeClaim's name, and the Secret's name and keys. A change that has to break one of these starts with an issue. To try an upgrade yourself, in a test cluster with the namespace from the README's step 2, pinning the context as CI does:

```bash
base=$(mktemp -d)
git archive origin/main deploy/chart/lemonnetes | tar -x -C "$base"
helm install lemonade "$base/deploy/chart/lemonnetes" --namespace lemonade --set devices=null --set backend=cpu --set settings.ctx_size=8192
kubectl -n lemonade rollout status deploy/lemonade --timeout=15m
kubectl apply --server-side --force-conflicts --field-manager=helm -f deploy/chart/lemonnetes/crds/
helm -n lemonade upgrade lemonade deploy/chart/lemonnetes --reset-then-reuse-values --set "devices.amd\.com/gpu=0" --set backend=cpu
```

Lemonnetes supports Kubernetes 1.35 to 1.37. CI runs 1.35 on kind and 1.37 everywhere else, and checks the chart against 1.35, 1.36, and 1.37, so use only APIs that 1.35 serves. The chart's `kubeVersion` refuses older clusters.

The end-to-end tests in [`tests/e2e`](../tests/e2e) run against a live install, through the port-forward and variables from the README's step 3. They unload every model, so use a test install:

```bash
python3 -m venv .venv
.venv/bin/pip install --require-hashes -r tests/requirements.txt
.venv/bin/pytest tests --backend vulkan
```

The Rust crates in [`crates`](../crates) build with the toolchain that [rust-toolchain.toml](../crates/rust-toolchain.toml) pins. With its `shuttle` feature, control's requests also run under thousands of thread schedules from [shuttle](https://github.com/awslabs/shuttle); when one fails, shuttle prints it for `shuttle::replay` to run again. To check them with nothing installed and nothing written to your home directory, run them in Rust's image, with its caches in `/tmp/l8s-cargo`, and run control's API-server tests against a throwaway [kind](https://kind.sigs.k8s.io) cluster on the Kubernetes CI uses. Those tests apply the custom resource definitions, the RBAC in [rbac.json](../crates/control/tests/rbac.json), and the admission policy in [admission.json](../crates/control/tests/admission.json) themselves:

```bash
mkdir -p /tmp/l8s-cargo
rust() {
  docker run --rm --network host --user "$(id -u):$(id -g)" -v /tmp/l8s-cargo:/cache -v "$PWD:/repo" -w /repo/crates \
    -e CARGO_HOME=/cache/cargo -e RUSTUP_HOME=/cache/rustup -e CARGO_TARGET_DIR=/cache/target -e L8S_KUBECONFIG=/cache/kubeconfig \
    docker.io/library/rust:1.100.0-slim-trixie@sha256:6f14b2b4b278ec0d50aa1d69541c304ce0f95e0f6268487aa9924af1c2e9aebe "$@"
}
rust sh -c 'cargo fmt --check && cargo clippy --all-targets --locked -- -D warnings && cargo test --locked'
rust sh -c 'cargo clippy -p control --all-targets --features shuttle --locked -- -D warnings && cargo test -p control --features shuttle --lib --locked'
kind create cluster --name l8s-test --kubeconfig /tmp/l8s-cargo/kubeconfig \
  --image kindest/node:v1.35.8@sha256:07b2536e30b803ed61d1677a79df6115f798ce64c80f9e22f6ed45afd09323c0
rust cargo test --locked --test kube -- --ignored
kind delete cluster --name l8s-test --kubeconfig /tmp/l8s-cargo/kubeconfig
```

The chart's [custom resource definitions](../deploy/chart/lemonnetes/crds) are control's, written by the CLI. After changing control's types, write them again with `rust cargo run -q --locked -p cli -- crds > deploy/chart/lemonnetes/crds/l8s.yaml`. The gateway's image and the CLI build from the [Dockerfile](../crates/Dockerfile): `docker build -t l8s-gateway crates`, and `docker build --target cli --output type=local,dest=/tmp/l8s-bin crates` for the CLI alone. To test through the gateway, load the image into your cluster, install with `-f tests/e2e/gateway.yaml --set gateway.enabled=true --set gateway.image=l8s-gateway --set node=<node>`, issue keys as the [end-to-end action](actions/e2e-cpu/action.yml) does, and pass `--gateway https://localhost:13308` to pytest with the keys and `GATEWAY_CA` set.

Install or upgrade with the backend you mean to test, such as `--set backend=vulkan`, and pass the same name to `--backend`. CI runs the end-to-end tests only on the CPU, so a pull request that changes the chart should also state which GPU backends and hardware they passed on. If you have no GPU to test on, say so, and a maintainer will run them.

Dependabot updates the actions, the test requirements, the Rust crates, and Lemonade's image in [values.yaml](../deploy/chart/lemonnetes/values.yaml), its tag and digest together. The other pins, such as the zizmor and Trivy images and the cargo-deny and cargo-about releases in [check.yml](workflows/check.yml) and [scan.yml](workflows/scan.yml), Helm, BuildKit, syft, the registry image, and Xcode in [release.yml](workflows/release.yml), Rust in rust-toolchain.toml, in the image above, and in the gateway's Dockerfile, the Dockerfile's zig, cargo-zigbuild, cargo-auditable, and cargo-about, and the versions in [cluster.sh](scripts/cluster.sh), the [end-to-end action](actions/e2e-cpu/action.yml), and the README, are updated by hand, along with the checksum or digest beside each. A new Rust or zig, or a new MinGW-w64 or GCC in the Dockerfile's Debian, also updates the versions and license texts in [about.hbs](../crates/about.hbs). Keep kind, the schema check, and the chart's `kubeVersion` on the oldest supported Kubernetes.

Admins release from the browser, as [RELEASING.md](RELEASING.md) describes. Once the chart's version is an alpha, every pull request checks that the README and the playbook install that version, of the chart and of the CLI.

## AI tools

Lemonnetes follows [Lemonade's AI content policy](https://github.com/lemonade-sdk/lemonade/blob/main/docs/dev/ai-content-policy.md). Write your issues, discussions, pull request descriptions, comments, and Discord messages yourself (or at least edit them yourself). You may use AI tools for code and reviews, but you're responsible for what you submit: understand it, review the full diff yourself, remove unrelated changes, test it locally, and credit the tool with a `Co-Authored-By:` trailer.

## License

What you contribute is licensed under [Apache-2.0](../LICENSE), as section 5 of the license sets out. There's no sign-off or contributor agreement, and new files need no license header.
