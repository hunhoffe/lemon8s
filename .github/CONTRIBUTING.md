# Contributing to Lemonnetes

Thanks for your interest in Lemonnetes! It's an experimental prototype at present, and its interfaces, structure, and even goals are subject to change. We welcome community interest and discussion.

Everyone taking part must follow the [Code of Conduct](CODE_OF_CONDUCT.md). Report vulnerabilities privately, as [SECURITY.md](SECURITY.md) describes.

## Issues and pull requests

Ask questions and share ideas in an issue or on [Lemonade's Discord](https://discord.gg/5xXzkMu8Zk). Small fixes can go straight to a pull request. Anything bigger, such as a new component or dependency, starts with an issue, so the approach is agreed before you write the code.

## Labels

Issues are labeled as Lemonade's are. To find a first contribution, filter by `good first issue` and the size that fits your time.

- **Kind,** one per issue, which the issue forms set: `bug`, `enhancement`, or `documentation`.
- **Size,** on issues ready to pick up: `size::small`, 4 hours of work or less; `size::medium`, 1 to 2 days; or `size::large`, 2 to 5 days.
- **Area,** one or more: `area::chart`, `area::gateway`, `area::control` (control, its custom resource definitions, and the policy crate), `area::cli`, `area::tools` (the code runner, the docs fetcher, and their templates), `area::agents` (deploy/coder and the agents playbook), and `area::ci` (.github and the test tooling). Pull requests get theirs, and `documentation` for docs, automatically from the files they change.
- **`good first issue`:** suits a first contribution, needs no GPU, and says how to check the result.
- **`rfc:open-for-comment`:** a design in [docs/proposals](../docs/proposals), open for discussion before anyone builds it.
- **`help wanted`:** outside experience or hardware would help.
- **`blocked`:** waits on a change upstream.

A pull request also gets `breaking` if an upgrade needs a step, or `security` for a security fix, so it lands in the right part of the release notes.

## How we build Lemonnetes

Lemonnetes follows [Lemonade's philosophy](https://github.com/lemonade-sdk/lemonade/blob/main/docs/dev/philosophy.md). In particular, if Kubernetes, K3s, Lemonade, or a maintained upstream tool already does the job, we use it instead of writing our own. We aim for wide compatibility over a strictly optimized configuration.

Before you ask for review, check your change the way reviewers will:

- **Nothing reinvented,** as above.
- **Nothing extra:** can anything be deleted or merged with no loss?
- **Said once:** is this logic, setting, or explanation already somewhere else?
- **Safe by default:** does it widen what anyone can reach, or weaken a default?
- **Holds up on a shared cluster:** upgrades, restarts, eviction, a full disk.
- **Clear to the person using it:** someone installing for the first time, or connecting an app.

## Run it from a clone

The README and the playbooks install the released chart and CLI. To run your changes, build the `l8s` CLI and the gateway's image from a clone, and install the clone's chart with them. On Linux, with Docker:

```bash
git clone https://github.com/lemonade-sdk/lemonnetes && cd lemonnetes
docker build --target cli --output . crates
docker build -t l8s-gateway:dev crates
docker save l8s-gateway:dev -o gateway.tar
./l8s install --chart deploy/chart/lemonnetes --model Qwen3-4B-Instruct-2507 --gateway-image l8s-gateway:dev --image-archive gateway.tar
```

On Windows, in PowerShell; `nerdctl` builds the image where Rancher Desktop's Kubernetes finds it:

```powershell
git clone https://github.com/lemonade-sdk/lemonnetes; cd lemonnetes
nerdctl build --target cli-windows --output type=local,dest=. crates
nerdctl --namespace k8s.io build -t l8s-gateway:dev crates
.\l8s.exe install --chart deploy/chart/lemonnetes --model Qwen3-4B-Instruct-2507 --gateway-image l8s-gateway:dev
```

The docs fetcher's image builds the same way, with `docker build -t l8s-docs-fetch:dev deploy/docs-fetch`, and `tools.docsFetch.image` names it. Other distributions take an image you built in their own way:

| Distribution | Load an image you built |
| --- | --- |
| K3s | `docker save <image> \| sudo k3s ctr images import -` |
| RKE2 | `docker save <image> \| sudo /var/lib/rancher/rke2/bin/ctr --address /run/k3s/containerd/containerd.sock -n k8s.io images import -` |
| kubeadm, with containerd | `docker save <image> \| sudo ctr -n k8s.io images import -` |
| k0s | `docker save <image> \| sudo k0s ctr images import -` |
| kind | `kind load docker-image <image>` |
| minikube | `minikube image load <image>` |

A CLI built this way has no release, so `l8s install` needs `--chart`; a release's CLI installs its release's chart by default. To follow a playbook from the clone, use `deploy/chart/lemonnetes` in place of `oci://ghcr.io/lemonade-sdk/charts/lemonnetes --version <version>`.

## Tests

A pull request can merge once the **Checks** job passes, which needs every check under the next three headings. On your first pull request, the checks start once a maintainer approves them.

### What every pull request runs

[The checks](workflows/check.yml) run:

- **Text:** spelling, Markdown, and links, and Lemonade's [comment check](https://github.com/lemonade-sdk/lemonade/blob/main/tools/check_comment_slop.py) on the lines a pull request changes.
- **Python:** lint and format.
- **Workflows and scripts:** actionlint, shellcheck, and [zizmor](https://docs.zizmor.sh/), which, among other things, refuses triggers, such as `pull_request_target`, that run with the repository's secrets on events outsiders can start.
- **The chart:**
  - lint, and the schema, with every model in its [catalog](../deploy/chart/lemonnetes/catalog.yaml);
  - [unit tests](../deploy/chart/lemonnetes/tests), run offline in the agents workspace's image without its Claude Code, so an agent there can run them too, and a check that the image's Helm and typos are the versions CI runs;
  - its alerts' and the dashboard's queries' tests, and the monitoring stack's recording rules', in promtool;
  - two renders with `apiKey.existingSecret` set, which must match, as GitOps users need; without it, each render generates new keys;
  - until February 2027, its lint and render with Helm 3.
- **The Rust crates:** format, lints, and tests, control's and the CLI's also against a kind cluster, and the CLI's natively on Windows, on x64 and Arm; their licenses, advisories, and notices; and that the chart's custom resource definitions are the ones control defines.

### The end-to-end tests, on the CPU

On Linux in K3s, kind, k0s, minikube, RKE2, kubeadm, and across hosts in k3d, each started by [cluster.sh](scripts/cluster.sh), and on Windows in [Rancher Desktop](https://rancherdesktop.io), each job:

1. builds the gateway and the `l8s` CLI, and loads the gateway's image with [load-image.sh](scripts/load-image.sh) (for Windows, a Linux job builds the image and the Windows CLI, and the Windows job loads the image into Rancher Desktop with `nerdctl`);
2. installs it with the chat engines in [gateway.yaml](../tests/e2e/gateway.yaml) and Lemonade's other engines in [engines.json](../tests/e2e/engines.json);
3. adds people with `l8s user add`, and issues keys with `l8s key create` as a member of `l8s:operators`;
4. reaches the gateway with `l8s env` and, without a load balancer, `l8s forward`;
5. checks that the chart's NetworkPolicy keeps other pods out, removing the policy to prove other pods then get through and restoring it before the tests, and applies the [playbook's](../docs/playbooks/lemonade-on-kubernetes.md#collect-its-metrics) metrics NetworkPolicy as written: a pod it admits must read `/metrics`, and another pod in its namespace must stay out;
6. runs [the gateway's tests](../tests/e2e/test_gateway.py) and, with agent-sandbox installed, [the tools' tests](../tests/e2e/test_tools.py), through the gateway over TLS;
7. runs the [agents playbook](../docs/playbooks/agents-with-coder.md)'s demo, [demo.sh](../deploy/coder/demo.sh), as a person does, but with [a small workspace](../tests/e2e/workspace) of its own in place of Claude Code's, since CI doesn't build or run Claude Code: from that workspace, with a person's key, a streamed request with a tool to the gateway's Messages API, as an agent sends it, must get its answer, and the internet and Lemonade's pod must stay out of reach.

| Cluster | The gateway's certificate | Also |
| --- | --- | --- |
| K3s | The chart's own, self-signed | The gateway through K3s's built-in load balancer at the host's address; the tests after an upgrade from the base branch's chart, as [Run the checks yourself](#run-the-checks-yourself) describes; the tests marked `slow`, which download more than 1 GB, such as image generation's model |
| kind | cert-manager's | Open WebUI and the dashboards, below |
| k0s | The chart's own | A namespace admin installs the chart, after a cluster admin applies its cluster-scoped objects, as the playbook's second install path says, and then installs it once more without the gateway, with `--skip-crds` and `gateway.enabled=false` alone |
| minikube, RKE2, and kubeadm | The chart's own | — |
| Several hosts, in k3d | The chart's own | Only the `llamacpp` engines' tests, chat, embeddings, and rerank, where its hosts.yaml places them |
| Rancher Desktop, on Windows | The chart's own | Every engine but Kokoro, the largest, with whisper.cpp transcribing a recording in [speech.wav](../tests/e2e/speech.wav) in place of Kokoro's speech, to stay within its time limit; the dashboards, below |

The other Linux jobs on one host run every engine's tests.

- **Open WebUI, on kind:** the job installs it as the [Connect apps](../docs/playbooks/connect-apps.md#open-webui) playbook says, gets a streamed answer through its API, checks that its model connections and its MCP client trust only the gateway's CA, and checks that its pod reaches the gateway, but not the internet or Lemonade's pod.
- **The dashboards, on kind and on Windows:** the job installs Prometheus and Perses with the [dashboards playbook](../docs/playbooks/dashboards.md)'s commands as written, with [dashboards.sh](scripts/dashboards.sh), and each query of the dashboard Perses loaded must answer through Perses as its panel needs, reading only metrics Prometheus knows:
  - a graph's must return data, a stat's one number, and the tables of what's wrong one row reading None, since CI's cluster is healthy;
  - the queries of the GPU and the host's sensors need only succeed, since runners have neither, as do the one for restarts and the percentiles and shares, which have no requests to measure once the stack is up;
  - a query that reads the View is checked for each of its five values;
  - every pod cAdvisor reports must have a scope;
  - no series stored in the workspaces', sandboxes', or Open WebUI's namespaces may carry a label beyond a short allowlist, so no pod, owner, or Job name.

### The install steps as written

Three more jobs run install steps as written, with the pull request's chart, on the CPU:

- the README's [Try it](../README.md#try-it), its Linux steps on K3s, and its Windows steps in PowerShell, in Rancher Desktop, with the image and CLI that the Windows build job makes, each checking the model's answer;
- the [demo playbook](../docs/playbooks/run-the-demo.md)'s steps, on kind: Open WebUI's answer, a program the code runner runs through `/mcp` with a person's key, and `demo.sh` reaching the gateway from its workspace.

A pull request has no release to download, so the README's jobs put its own CLI where the download would leave it, and install its chart, packaged with its gateway's image pinned as the release pins it, in place of the release's. The jobs that run a playbook's commands upgrade with the pull request's chart in place of the release's too.

### The release's dry run

Each pull request also runs the [Release](workflows/release.yml) workflow's dry run, which builds what a release publishes and publishes nothing: the gateway's and the docs fetcher's images for amd64 and arm64, the CLI for Linux, macOS, and Windows, each on amd64 and arm64, and the third-party notices. It builds each twice, on different runners, and fails unless both match byte for byte, as a release needs, and it runs each CLI on its own platform.

### Every week

Every week, and whenever `main`'s values.yaml or the chart's test values change, [a scan](workflows/scan.yml) checks every image the chart runs with every value set and with several hosts, with Trivy, and lists their HIGH and CRITICAL vulnerabilities that have a fix on the repository's **Security** tab. The gateway's and the docs fetcher's images, which `main`'s values.yaml leaves empty, are scanned when a release builds them. On a pull request that changes those values, the scan fails on any such vulnerability instead, since a fork's read-only token can't upload results. That gate skips the ones [trivyignore.yaml](trivyignore.yaml) lists, which have no fixed image upstream yet, until each entry's `expired_at`, about 30 days after it's added; the weekly scan still lists them.

### Run the checks yourself

To run the checks yourself, you need Docker, kubectl, [kind](https://kind.sigs.k8s.io) 0.33.0, [Helm](https://helm.sh/docs/intro/install/) 4.3.2, Python 3.12, `jq`, and `openssl`; none needs a GPU. Run the commands below in one shell, from the repository's root. `pin` prints the image or URL CI uses, from check.yml or the file you name, so they stay in step with CI. Set up, then check spelling, Python, Markdown, and links, with the versions check.yml's actions run:

```bash
pin() { grep -om1 -- "$1[^ \"']*" "${2:-.github/workflows/check.yml}"; }
python3 -m venv .venv
.venv/bin/pip install --require-hashes -r tests/requirements.txt
.venv/bin/pip install "ruff==$(sed -n 's/^  RUFF_VERSION: //p' .github/workflows/check.yml)" \
  "typos==$(sed -n 's|.*crate-ci/typos@[0-9a-f]* # v||p' .github/workflows/check.yml)"
.venv/bin/typos
.venv/bin/ruff check
.venv/bin/ruff format --check
docker run --rm -v "$PWD:/workdir:ro" docker.io/davidanson/markdownlint-cli2:v0.24.2 \
  --config .github/.markdownlint.yaml "**/*.md" "#.venv" "#.demo" "#.pytest_cache"
docker run --rm -v "$PWD:/input:ro" -w /input docker.io/lycheeverse/lychee:0.24.2 \
  --offline --include-fragments --no-progress --hidden .
```

The chart: lint, with every catalog model checked against the schema, two renders that must match, the schema check against Kubernetes 1.35, 1.36, and 1.37, and the unit tests:

```bash
out=$(mktemp -d)
every=deploy/chart/lemonnetes/tests/all-values.yaml
helm lint --strict deploy/chart/lemonnetes --set "deviceGroups={992}" --set gateway.enabled=false
helm lint --strict deploy/chart/lemonnetes -f "$every"
helm lint --strict deploy/chart/lemonnetes -f deploy/chart/lemonnetes/tests/hosts-values.yaml --kube-version 1.37.2
catalog=$(docker run --rm -i "$(pin docker.io/mikefarah/yq:)" -o=json -I=0 .models < deploy/chart/lemonnetes/catalog.yaml)
helm lint --strict deploy/chart/lemonnetes --set gateway.enabled=false --set "deviceGroups={992}" \
  --set "gateway.apiServer.cidrs={192.0.2.1/32}" --set "gateway.apiServer.ports={6443}" --set-json "models=$catalog"
{
  helm template lemonade deploy/chart/lemonnetes --set "deviceGroups={992}" --set gateway.enabled=false
  echo ---
  helm template lemonade deploy/chart/lemonnetes -f "$every" | tee "$out/every.yaml"
  echo ---
  helm template lemonade deploy/chart/lemonnetes -f deploy/chart/lemonnetes/tests/hosts-values.yaml --kube-version 1.37.2
} > "$out/chart.yaml"
helm template lemonade deploy/chart/lemonnetes -f "$every" | diff "$out/every.yaml" -
crds=$(pin https://raw.githubusercontent.com/datreeio/)
for kubernetes in 1.35.0 1.36.0 1.37.2; do
  docker run --rm -i "$(pin ghcr.io/yannh/kubeconform:)" -strict -summary -kubernetes-version "$kubernetes" \
    -schema-location default -schema-location "$crds" -skip Model,ModelDeployment,Tool,SandboxTemplate,SandboxWarmPool - < "$out/chart.yaml"
done
docker build --target tools -t l8s-workspace-tools deploy/coder/claude-code
docker run --rm --network none --user "$(id -u):$(id -g)" -e HOME=/tmp -v "$PWD/deploy/chart:/chart" -w /chart \
  l8s-workspace-tools helm unittest lemonnetes
```

The workflows and scripts:

```bash
docker run --rm -v "$PWD:/repo" -w /repo "$(pin docker.io/rhysd/actionlint:)" -color
docker run --rm -v "$PWD:/repo" -w /repo --entrypoint shellcheck "$(pin docker.io/rhysd/actionlint:)" \
  .github/scripts/*.sh deploy/coder/*.sh deploy/coder/claude-code/*.sh tests/e2e/workspace/*.sh
docker run --rm -v "$PWD:/repo:ro" -w /repo "$(pin ghcr.io/zizmorcore/zizmor:)" --offline .
```

In K3s, the end-to-end tests run after an upgrade: the job installs the base branch's chart, downloads a model, applies the pull request's custom resource definitions, and upgrades to its chart, with the gateway, using the [playbook's](../docs/playbooks/lemonade-on-kubernetes.md#change-a-setting) command for running on the CPU only. It then installs the PodMonitor CRD and turns on the chart's PodMonitor with the playbook's command. After the tests, it rolls back, upgrades again, uninstalls, and installs again, checking that the model stays on its volume throughout and the keys stay the same until the uninstall. To try an upgrade yourself, in a test cluster with a namespace `lemonade` labeled `pod-security.kubernetes.io/enforce=restricted`, as the run on kind below makes it:

```bash
base=$(mktemp -d)
git archive origin/main deploy/chart/lemonnetes | tar -x -C "$base"
helm install lemonade "$base/deploy/chart/lemonnetes" --namespace lemonade --set devices=null --set backend=cpu --set settings.ctx_size=8192 --set gateway.enabled=false
kubectl -n lemonade rollout status deploy/lemonade --timeout=15m
kubectl apply --server-side --force-conflicts --field-manager=helm -f deploy/chart/lemonnetes/crds/
helm -n lemonade upgrade lemonade deploy/chart/lemonnetes --reset-then-reuse-values --set "devices.amd\.com/gpu=0" --set backend=cpu --set gateway.enabled=false
```

The end-to-end tests in [`tests/e2e`](../tests/e2e) run against a live install. They unload every model, so use a test install. Each test has 10 minutes: past that, pytest prints every thread's stack and ends the run. Each failure prints as it happens, and again in pytest's summary, so a timeout doesn't lose it. Against the README's install on a GPU, through a port-forward to Lemonade's pod with its own key, as below, pass the backend and the model it declares:

```bash
.venv/bin/pytest tests --backend vulkan --model Qwen3-4B-Instruct-2507
```

With no GPU, run them as the [end-to-end action](actions/e2e-cpu/action.yml) does: in a kind cluster of your own, on the CPU, with the test model in [models.yaml](../tests/e2e/models.yaml), the gateway's chat engines in [gateway.yaml](../tests/e2e/gateway.yaml), and Lemonade's other engines, with their models, in [engines.json](../tests/e2e/engines.json). [cluster.sh](scripts/cluster.sh) starts the cluster as CI does; outside CI, it keeps its files in a new temporary directory and prints the `KUBECONFIG` and `PATH` to use last. It starts kind, k0s, minikube, and k3d, and refuses K3s, RKE2, and kubeadm, which change the host:

```bash
eval "$(bash .github/scripts/cluster.sh kind | tail -n 2)"
docker build -t l8s-gateway:ci crates
docker build --target cli --output type=local,dest=/tmp/l8s-bin crates
kind load docker-image l8s-gateway:ci --name l8s
mkdir -p /tmp/l8s-e2e
printf 'gateway: {enabled: true, image: l8s-gateway:ci}\nnode: %s\nservice: {type: ClusterIP}\n' \
  "$(kubectl get nodes -o jsonpath='{.items[0].metadata.name}')" > /tmp/l8s-e2e/gateway.yaml
kubectl create namespace lemonade
kubectl label namespace lemonade pod-security.kubernetes.io/enforce=restricted
helm install lemonade deploy/chart/lemonnetes --namespace lemonade --set devices=null --set backend=cpu \
  --set settings.ctx_size=8192 -f tests/e2e/models.yaml -f tests/e2e/gateway.yaml -f tests/e2e/engines.json -f /tmp/l8s-e2e/gateway.yaml
kubectl -n lemonade rollout status deploy/lemonade --timeout=15m
kubectl -n lemonade rollout status deploy/lemonade-gateway --timeout=5m
```

The Service is the gateway's, so test Lemonade itself on its pod, with its own key:

```bash
kubectl -n lemonade port-forward deploy/lemonade 13308:13305 >/tmp/l8s-e2e/port-forward.log 2>&1 &
forward=$!
curl -sf --retry 60 --retry-delay 1 --retry-all-errors -o /dev/null http://localhost:13308/live
export OPENAI_BASE_URL=http://localhost:13308/v1
OPENAI_API_KEY=$(kubectl -n lemonade get secret lemonade-api-key -o jsonpath='{.data.api-key}' | base64 -d)
export OPENAI_API_KEY
.venv/bin/pytest tests --backend cpu --model Qwen3-0.6B
kill "$forward"
```

Then issue keys as a member of `l8s:operators`, one closed, one expired, and one to each of four people who share the finance engine (`KEYS_PEOPLE`), and run the gateway's tests, then the download Job's; both upgrade the install, so they run only with `--upgrades`. `-m "not slow"` skips the tests marked `slow`, which download more than 1 GB; run them with `-m slow`. Control deletes the expired Session after every one made before it, so once it's gone, the gateway knows every key:

```bash
export PATH=/tmp/l8s-bin:$PATH
l8s user add ana --clearance finance,legal
l8s user add lee --clearance legal
for n in $(seq 4); do l8s user add "person-$n" --clearance finance; done
export L8S_AS=ci-operator L8S_AS_GROUPS=l8s:operators
KEY_FINANCE=$(l8s key create --user ana --label finance --expires 1h)
KEY_FINANCE_LEGAL=$(l8s key create --user ana --label finance,legal --expires 1h)
KEY_LEGAL=$(l8s key create --user lee --label legal --expires 1h)
KEY_CLOSED=$(l8s key create --user lee --label legal --expires 1h)
printf '%s' "$KEY_CLOSED" | l8s key close
KEYS_PEOPLE=$(for n in $(seq 4); do l8s key create --user "person-$n" --label finance --expires 1h; done)
KEY_EXPIRED=l8s-$(openssl rand -hex 32)
expired=$(printf '%s' "$KEY_EXPIRED" | sha256sum | cut -d' ' -f1)
uid=$(kubectl -n lemonade get user lee -o jsonpath='{.metadata.uid}')
kubectl -n lemonade create --as ci-operator --as-group l8s:operators -f - <<EOF
{apiVersion: l8s.io/v1alpha1, kind: Session, spec: {label: [legal], expiresAt: "2026-01-01T00:00:00Z"},
 metadata: {name: $expired, ownerReferences: [{apiVersion: l8s.io/v1alpha1, kind: User, name: lee, uid: $uid}]}}
EOF
export KEY_FINANCE KEY_FINANCE_LEGAL KEY_LEGAL KEY_CLOSED KEY_EXPIRED KEYS_PEOPLE
l8s forward >/tmp/l8s-e2e/port-forward-gateway.log 2>&1 &
eval "$(l8s env --shell sh --gateway-url https://localhost:13308/v1)"
export GATEWAY_CA=$L8S_CA
curl -sf --cacert "$GATEWAY_CA" --retry 60 --retry-delay 1 --retry-all-errors -o /dev/null https://localhost:13308/readyz
kubectl -n lemonade wait --for=delete "session/$expired" --timeout=2m
.venv/bin/pytest tests/e2e/test_gateway.py --backend cpu --model Qwen3-0.6B --gateway https://localhost:13308 --upgrades -m "not slow"
.venv/bin/pytest tests/e2e/test_download.py --upgrades
```

End the port-forward and delete the cluster with `kind delete cluster --name l8s` when you're done.

The Rust crates in [`crates`](../crates) build with the toolchain that [rust-toolchain.toml](../crates/rust-toolchain.toml) pins. With their `shuttle` feature, control's requests and the gateway's admission to engines also run under thousands of thread schedules from [shuttle](https://github.com/awslabs/shuttle); when one fails, shuttle prints it for `shuttle::replay` to run again. To check them with nothing installed and nothing written to your home directory, run them in Rust's image, with its caches in `/tmp/l8s-cargo`, and run control's and the CLI's API-server tests against a throwaway [kind](https://kind.sigs.k8s.io) cluster on the Kubernetes CI uses. Those tests apply the custom resource definitions, the RBAC in [rbac.json](../crates/control/tests/rbac.json), and the admission policy in [admission.json](../crates/control/tests/admission.json) themselves:

```bash
mkdir -p /tmp/l8s-cargo
rust() {
  docker run --rm --network host --user "$(id -u):$(id -g)" -v /tmp/l8s-cargo:/cache -v "$PWD:/repo" -w /repo/crates \
    -e CARGO_HOME=/cache/cargo -e RUSTUP_HOME=/cache/rustup -e CARGO_TARGET_DIR=/cache/target -e L8S_KUBECONFIG=/cache/kubeconfig \
    "$(pin docker.io/library/rust: crates/Dockerfile)" "$@"
}
rust cargo fmt --all --check
rust cargo clippy --workspace --all-targets --locked -- -D warnings
rust cargo clippy -p control -p gateway --all-targets --features shuttle --locked -- -D warnings
rust cargo test --workspace --locked
rust cargo test -p control --features shuttle --lib --locked
rust cargo test -p gateway --features shuttle --bins --locked
kind create cluster --name l8s-test --wait 5m --kubeconfig /tmp/l8s-cargo/kubeconfig --image "$(pin kindest/node: .github/scripts/cluster.sh)"
rust cargo test --workspace --locked --test kube -- --ignored
kind delete cluster --name l8s-test --kubeconfig /tmp/l8s-cargo/kubeconfig
```

The chart's [custom resource definitions](../deploy/chart/lemonnetes/crds) are control's, written by the CLI, and CI fails if they differ, which `rust cargo run -q --locked -p cli -- crds | diff - deploy/chart/lemonnetes/crds/l8s.yaml` checks. After changing control's types, write them again with `rust cargo run -q --locked -p cli -- crds > deploy/chart/lemonnetes/crds/l8s.yaml`. The gateway's image and the CLI build from the [Dockerfile](../crates/Dockerfile), as the run on kind above does.

Install or upgrade with the backend you mean to test, such as `--set backend=vulkan`, and pass the same name to `--backend`. CI runs the end-to-end tests only on the CPU, so a pull request that changes the chart should also state which GPU backends and hardware they passed on. If you have no GPU to test on, say so, and a maintainer will run them.

### Rules for chart changes

- **Never need `null` to turn a value off.** An upgrade with `--reset-then-reuse-values` drops a `null` that overrides a stored value, and the chart's default comes back, so use 0, `false`, or an empty string.
- **Keep what an install of `main`'s chart relies on:** the values `main` accepts, the selector labels, the PersistentVolumeClaim's name, and the Secret's name and keys, as the upgrade test on K3s checks. A change that has to break one of these starts with an issue.
- **Use only APIs that Kubernetes 1.35 serves.** Lemonnetes supports Kubernetes 1.35 to 1.37. CI runs 1.35 on kind and 1.37 everywhere else, and checks the chart against 1.35, 1.36, and 1.37. The chart's `kubeVersion` refuses older clusters.

### Pinned versions

| Updated by | Pins |
| --- | --- |
| Dependabot | The actions; the test requirements and the docs fetcher's; the Rust crates and the toolchain in rust-toolchain.toml; the base images of the Dockerfiles in crates, deploy/coder/claude-code, deploy/docs-fetch, and tests/e2e/workspace; Lemonade's image in [values.yaml](../deploy/chart/lemonnetes/values.yaml), its tag and digest together; and the agents template's Terraform providers |
| Hand, in [check.yml](workflows/check.yml) and [scan.yml](workflows/scan.yml) | The zizmor, Trivy, and yq images, Helm, and the cargo-deny and cargo-about releases |
| Hand, in [release.yml](workflows/release.yml) | Helm, BuildKit, syft, the registry image, Xcode, and cargo-deny, as check.yml pins it |
| Hand, in the gateway's [Dockerfile](../crates/Dockerfile) | Rust's version, `RUSTUP_TOOLCHAIN`, with each Dependabot bump of rust-toolchain.toml; zig, cargo-zigbuild, cargo-auditable, which the macOS build also installs, and cargo-about |
| Hand, in the agents workspace's [Dockerfile](../deploy/coder/claude-code/Dockerfile) | Helm, typos, and Claude Code |
| Hand, in [sources.txt](../deploy/docs-fetch/sources.txt) | The sources of the docs fetcher's copyleft code, with each change of its lxml or base image; the Release workflow fails until they match |
| Hand, elsewhere | The versions in [cluster.sh](scripts/cluster.sh), the [end-to-end action](actions/e2e-cpu/action.yml), the CLI's [install.rs](../crates/cli/src/install.rs), the README, the playbooks, with Open WebUI's image in its [values](../deploy/open-webui/values.yaml), and the dashboards' images in [deploy/monitoring](../deploy/monitoring) |

Each pin by hand changes with the checksum or digest beside it. A new Rust or zig, or a new MinGW-w64 or GCC in the Dockerfile's Debian, also updates the versions and license texts in [about.hbs](../crates/about.hbs). Keep kind, the schema check, and the chart's `kubeVersion` on the oldest supported Kubernetes.

Admins release from the browser, as [RELEASING.md](RELEASING.md) describes. Every pull request checks that the chart's version is an alpha, and that the README and the playbooks use it everywhere: in the chart's `--version`, the CLI's downloads, and the tag the agents demo clones.

## AI tools

Lemonnetes follows [Lemonade's AI content policy](https://github.com/lemonade-sdk/lemonade/blob/main/docs/dev/ai-content-policy.md). Write your issues, discussions, pull request descriptions, comments, and Discord messages yourself (or at least edit them yourself). You may use AI tools for code and reviews, but you're responsible for what you submit: understand it, review the full diff yourself, remove unrelated changes, test it locally, and credit the tool with a `Co-Authored-By:` trailer.

## License

What you contribute is licensed under [Apache-2.0](../LICENSE), as section 5 of the license sets out. There's no sign-off or contributor agreement, and new files need no license header.
