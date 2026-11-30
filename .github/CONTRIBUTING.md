# Contributing to lemon8s

Thanks for your interest in lemon8s! It's an experimental prototype at present, and its interfaces, structure, and even goals are subject to change. We welcome community interest and discussion.

Everyone taking part must follow the [Code of Conduct](CODE_OF_CONDUCT.md). Report vulnerabilities privately, as [SECURITY.md](SECURITY.md) describes.

## Issues and pull requests

Ask questions and share ideas in an issue or on [Lemonade's Discord](https://discord.gg/5xXzkMu8Zk). Small fixes can go straight to a pull request. Anything bigger, such as a new component or dependency, starts with an issue, so the approach is agreed before you write the code.

## How we build lemon8s

lemon8s follows [Lemonade's philosophy](https://github.com/lemonade-sdk/lemonade/blob/main/docs/dev/philosophy.md). In particular, if Kubernetes, K3s, Lemonade, or a maintained upstream tool already does the job, we use it instead of writing our own. We aim for wide compatibility over a strictly optimized configuration.

Before you ask for review, check your change the way reviewers will:

- **Nothing reinvented,** as above.
- **Nothing extra:** can anything be deleted or merged with no loss?
- **Said once:** is this logic, setting, or explanation already somewhere else?
- **Safe by default:** does it widen what anyone can reach, or weaken a default?
- **Holds up on a shared cluster:** upgrades, restarts, eviction, a full disk.
- **Clear to the person using it:** someone installing for the first time, or connecting an app.

## Tests

Every pull request runs [the checks](workflows/check.yml): spelling, Markdown, and links; Python lint and format; the chart's lint, schema, and [unit tests](../deploy/chart/lemon8s/tests), and until February 2027 its lint and render with Helm 3; the workflows and scripts, with actionlint, shellcheck, and [zizmor](https://docs.zizmor.sh/); and Lemonade's [comment check](https://github.com/lemonade-sdk/lemonade/blob/main/tools/check_comment_slop.py) on the lines a pull request changes. The chart must render the same twice with `apiKey.existingSecret` set, as GitOps users need; without it, each render generates new keys. Among other things, zizmor refuses triggers, such as `pull_request_target`, that run with the repository's secrets on events outsiders can start. On the CPU, the end-to-end tests below and a check that the chart's NetworkPolicy keeps other pods out run on Linux in K3s, kind, k0s, minikube, RKE2, and kubeadm, each started by [cluster.sh](scripts/cluster.sh), and on Windows in [Rancher Desktop](https://rancherdesktop.io). That check removes the policy to prove other pods then get through, and restores it before the tests. A second check applies the [playbook's](../docs/playbooks/lemonade-on-kubernetes.md#collect-its-metrics) metrics NetworkPolicy as written: a pod it admits must read `/metrics`, and another pod in its namespace must stay out. A pull request can merge once the **Checks** job passes, which needs all of these. On your first pull request, the checks start once a maintainer approves them.

Every week, and whenever `main`'s values.yaml changes, [a scan](workflows/scan.yml) checks the chart's Lemonade image with Trivy and lists its HIGH and CRITICAL vulnerabilities that have a fix on the repository's **Security** tab. The scan doesn't run on pull requests, because a fork's read-only token can't upload its results.

In K3s, the end-to-end tests run after an upgrade: the job installs the base branch's chart, downloads a model, and upgrades to the pull request's chart with the [playbook's](../docs/playbooks/lemonade-on-kubernetes.md#change-a-setting) command for running on the CPU only. It then installs the PodMonitor CRD and turns on the chart's PodMonitor with the playbook's command. After the tests, it rolls back, upgrades again, uninstalls, and installs again, checking that the model stays on its volume throughout and the keys stay the same until the uninstall. So a chart change must keep what an install of `main`'s chart relies on: the values `main` accepts, the selector labels, the PersistentVolumeClaim's name, and the Secret's name and keys. A change that has to break one of these starts with an issue. To try an upgrade yourself, in a test cluster with the namespace from the README's step 2, pinning the context as CI does:

```bash
base=$(mktemp -d)
git archive origin/main deploy/chart/lemon8s | tar -x -C "$base"
helm install lemonade "$base/deploy/chart/lemon8s" --namespace lemonade --set devices=null --set backend=cpu --set settings.ctx_size=8192
kubectl -n lemonade rollout status deploy/lemonade --timeout=15m
helm -n lemonade upgrade lemonade deploy/chart/lemon8s --reset-then-reuse-values --set "devices.amd\.com/gpu=0" --set backend=cpu
```

lemon8s supports Kubernetes 1.35 to 1.37. CI runs 1.35 on kind and 1.37 everywhere else, and checks the chart against 1.35, 1.36, and 1.37, so use only APIs that 1.35 serves. The chart's `kubeVersion` refuses older clusters.

The end-to-end tests in [`tests/e2e`](../tests/e2e) run against a live install, through the port-forward and variables from the README's step 3. They unload every model, so use a test install:

```bash
python3 -m venv .venv
.venv/bin/pip install --require-hashes -r tests/requirements.txt
.venv/bin/pytest tests --backend vulkan
```

Install or upgrade with the backend you mean to test, such as `--set backend=vulkan`, and pass the same name to `--backend`. CI runs the end-to-end tests only on the CPU, so a pull request that changes the chart should also state which GPU backends and hardware they passed on. If you have no GPU to test on, say so, and a maintainer will run them.

Dependabot updates the actions, the test requirements, and Lemonade's image in [values.yaml](../deploy/chart/lemon8s/values.yaml), its tag and digest together. The other pins, such as the zizmor and Trivy images in [check.yml](workflows/check.yml) and [scan.yml](workflows/scan.yml), Helm in [release.yml](workflows/release.yml), and the versions in [cluster.sh](scripts/cluster.sh), the [end-to-end action](actions/e2e-cpu/action.yml), and the README, are updated by hand, along with the checksum or digest beside each. Keep kind, the schema check, and the chart's `kubeVersion` on the oldest supported Kubernetes.

Admins release from the browser, as [RELEASING.md](RELEASING.md) describes. Once the chart's version is an alpha, every pull request checks that the README installs that version.

## AI tools

lemon8s follows [Lemonade's AI content policy](https://github.com/lemonade-sdk/lemonade/blob/main/docs/dev/ai-content-policy.md). Write your issues, discussions, pull request descriptions, comments, and Discord messages yourself (or at least edit them yourself). You may use AI tools for code and reviews, but you're responsible for what you submit: understand it, review the full diff yourself, remove unrelated changes, test it locally, and credit the tool with a `Co-Authored-By:` trailer.

## License

What you contribute is licensed under [Apache-2.0](../LICENSE), as section 5 of the license sets out. There's no sign-off or contributor agreement, and new files need no license header.
