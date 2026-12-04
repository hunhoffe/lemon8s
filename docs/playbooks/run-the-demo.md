# Run the demo

The demo shows one team's private AI on its own hosts:

- a person reads Kubernetes's documentation through a chat in Open WebUI;
- Claude Code fixes an issue in this repository from a Coder workspace, running a check in the shared code runner;
- a dashboard shows the hosts' GPUs and the gateway's traffic.

Every request goes through the gateway, with the person's own key, to Lemonade on the hosts' GPUs; no cloud model is called. Each step links to the playbook that explains it; [On one host](#on-one-host) is the smaller variant.

## What you need

- **Two or more Linux hosts with AMD GPUs** on one LAN, with the ports [Run it on several hosts](several-hosts.md) lists. The K3s server needs `curl`, `git`, Docker, Helm, `kubectl`, `jq`, and `openssl`. The model, Qwen3.6-35B-A3B, unsloth's UD-Q4_K_XL GGUF with its F16 `mmproj` file, pinned by the chart's [catalog](../../deploy/chart/lemonnetes/catalog.yaml), downloads 23.3 GB.
- **Without a GPU,** the steps run on one host's CPU, as [On the CPU](#on-the-cpu) says, but the coding task needs the GPU's model.

## Set it up

Run these on the K3s server, from a clone of the repository at the release's tag, as the agents playbook's [Run the demo](agents-with-coder.md#run-the-demo) makes.

1. Download the `l8s` CLI, as the README's [Try it](../../README.md#try-it) does. Then install Lemonnetes on the hosts, as [Run it on several hosts](several-hosts.md) steps 1 to 6 do, with these `models`, `engines`, and `engineParallel` in step 5's values. Name your nodes, from `kubectl get nodes`, in place of `host-2` and `host-3`:

   ```yaml
   models: [Qwen3.6-35B-A3B]
   engines:
     - {name: qwen-1, model: Qwen3.6-35B-A3B, tags: [], ctxSize: 65536, host: host-2}
     - {name: qwen-2, model: Qwen3.6-35B-A3B, tags: [], ctxSize: 65536, host: host-3}
   engineParallel: 2
   ```

   The gateway keeps each conversation on an engine while it has room. Each engine has two slots of 65,536 tokens, since one Claude Code session already sends side requests beside its own, as [Run the demo](agents-with-coder.md#run-the-demo) says; Claude Code passed 15 of 15 tasks at these settings, for about 2 GB more GTT than one slot of 32,768 ([findings](../findings.md#through-the-gateway-on-a-strix-halos-gpu-with-claude-codes-answers-capped-qwen36-35b-a3b-passed-15-of-15-tasks-at-each-of-four-settings-and-never-compacted-in-60-runs)). `./l8s status` shows each host's Lemonade and engine ready once the model is on both. Then set who issues keys, as `l8s install` would: `export L8S_AS=$USER L8S_AS_GROUPS=l8s:operators`.
2. Put the same `models`, `engines`, and `engineParallel` in [demo.yaml](../../deploy/coder/demo.yaml), since the demo's script replaces the release's engines with its own. Then run the script with the first engine's host. It installs Coder, makes ana its first user, gives ana a Lemonnetes User and a key, and creates ana's workspace, `demo`, with each answer capped at 8,192 tokens, an eighth of the engine's `ctxSize`, as the template's `max_output_tokens`, and Claude Code's context, `context_tokens`, at the engine's `ctxSize`:

   ```bash
   deploy/coder/demo.sh --distribution k3s --release lemonade --host host-2
   ```

3. Turn on the code runner: install agent-sandbox, as [Give keys shared tools](shared-tools.md#turn-tools-on) step 1 does, then turn tools on without tags, so they serve keys with no tags, such as ana's:

   ```bash
   helm -n lemonade upgrade lemonade oci://ghcr.io/lemonade-sdk/charts/lemonnetes --version 0.1.0-alpha --reset-then-reuse-values --set tools.enabled=true
   ```

4. Turn on the docs fetcher with its example's sites, `kubernetes.io`, `helm.sh`, and `docs.github.com`, as [Give keys shared tools](shared-tools.md#turn-tools-on) step 4 does.
5. Install Open WebUI for ana and make its first account, as [Connect apps](connect-apps.md#open-webui) steps 1 to 3 do. Give it the shared tools at `https://lemonade.lemonade.svc:13308/mcp`, with the key Connect apps step 1 left in `L8S_KEY`, as the Open WebUI line of [Give keys shared tools](shared-tools.md#turn-tools-on) step 3 says.
6. Install Prometheus and Perses, with the gateway's metrics and the dashboard, as [Install Prometheus and Perses](dashboards.md#install-prometheus-and-perses) does, and open the dashboard, as [Open it](dashboards.md#open-it) does.
7. Set up the CLIs `demo.sh` left in `.demo`, as [Give a person an agent](agents-with-coder.md#give-a-person-an-agent) does. Bring this repository in on a branch, `chart-pod-annotations` in place of `my-change`, and set the agent's commit name and email, as [Work on a repository](agents-with-coder.md#work-on-a-repository) steps 1 and 2 do. Then connect Claude Code to the shared tools, as the Claude Code line of [Give keys shared tools](shared-tools.md#turn-tools-on) step 3 says, and check that the chart's tests pass before the task:

   ```bash
   coder ssh demo -- sh -s <<'EOF'
   claude mcp add --transport http -s user l8s "$ANTHROPIC_BASE_URL/mcp" --header 'Authorization: Bearer ${L8S_KEY}'
   cd lemonnetes && git status && helm unittest deploy/chart/lemonnetes | grep '^Tests:'
   EOF
   ```

## What you'll see

1. **The hosts, ready:** `./l8s status` on the K3s server lists each host, its Lemonade, the gateway, and the two engines, each on its host and ready.
2. **A chat that reads documentation:** in Open WebUI, ask Qwen3.6-35B-A3B a question that needs a page, such as "Read <https://kubernetes.io/docs/concepts/overview/working-with-objects/annotations/> with the docs fetcher, and tell me when to use an annotation rather than a label." The chat shows its `docs-fetch_fetch` call, then streams an answer from the page.
3. **Claude Code at work:** run `cd lemonnetes && claude` in the workspace's **Terminal**, or `coder ssh -t demo -- 'cd lemonnetes && claude'`, as [Open Claude Code](agents-with-coder.md#open-claude-code) says; the **Claude Code** button opens the home folder instead. Trust the folder and paste [the task](#the-coding-task). Claude Code then works through it: its new tests failing, the change, a check of the refusal rule through `code-runner_run`, the chart's checks, a commit, and the pull request's description. How often a local model finishes this task at these settings isn't measured, so it may need a nudge or a second try.
4. **The hosts' load:** on the dashboard, **GPU busy** and **GPU memory used** rise on the host serving Claude Code, as do the agents' lines of **Tokens per second**, **Requests in each engine**, and **Time to first token**, and **Serving's request mix** between agents and chat. A request that offers tools counts as an agent's, so Open WebUI's chats count as agents' when it sends its tools. The View switches the CPU and memory graphs between **People's work**, Open WebUI, and **Agents' work**, the workspace, as [What each graph shows](dashboards.md#what-each-graph-shows) explains.
5. **The change, reviewed:** take the branch and the description out and review them, as [Work on a repository](agents-with-coder.md#work-on-a-repository) step 4 does, with `chart-pod-annotations` in place of `my-change`. Write the pull request in your own words, as [CONTRIBUTING.md](../../.github/CONTRIBUTING.md#ai-tools) asks.

### The coding task

[Issue 67](https://github.com/lemonade-sdk/lemonnetes/issues/67) is a chart change with tests, which the workspace can check offline. Paste this into Claude Code:

```text
Fix issue 67 of this repository. The workspace has no internet, so here is its text:

---
# Let operators add annotations and labels to Lemonnetes's pods

Teams often need their own annotations and labels on the pods a chart runs: for a service mesh's sidecar injection, a backup tool's opt-out, a cost-allocation label, or a monitoring scrape hint. Lemonnetes's chart has no way to add them today. `values.yaml` has `nodeSelector`, `tolerations`, and `affinity` for placement, but no `podAnnotations` or `podLabels`.

What to do:
1. Add `podAnnotations` and `podLabels` to `deploy/chart/lemonnetes/values.yaml` and `values.schema.json`, both maps of strings, empty by default, for Lemonade's pod, and the same two under `gateway` for the gateway's pod.
2. Render them into the pod templates of `templates/deployment.yaml` and `templates/gateway.yaml`, beside the chart's own annotations and labels.
3. The chart's own labels must win: a `podLabels` entry can't change the labels the Services and NetworkPolicies select on (`app.kubernetes.io/name`, `app.kubernetes.io/instance`, `app.kubernetes.io/component`), so refuse such a key with a clear message.

Done when:
- helm-unittest tests show each value rendered onto its pod, empty values rendering nothing, and a selector label refused;
- `helm lint --strict` and the two-renders check pass;
- the playbook's "Change a setting" list names the new values in one line.
---

Work in this order:
1. Read .github/CONTRIBUTING.md and the chart's existing tests in deploy/chart/lemonnetes/tests.
2. Write the helm-unittest tests first, run `helm unittest deploy/chart/lemonnetes`, and show that they fail.
3. Implement the change.
4. Check the refusal rule from step 3 with the code-runner_run tool, which runs a short program in a sandbox that can't see your files: write a Python function that takes a dict of pod labels and returns the selector keys it would refuse, and assert that {"team": "a", "app.kubernetes.io/name": "x"} refuses only app.kubernetes.io/name, with the data in the program.
5. Run `helm unittest deploy/chart/lemonnetes`, the `helm lint --strict` commands and the two-renders check from CONTRIBUTING.md's chart section (skip the catalog lint, which needs yq, and kubeconform, which needs the internet), and `typos --config .github/typos.toml`. All must pass.
6. Commit on the current branch, chart-pod-annotations, with a short message.
7. Write a pull request description to ~/pr.md: what changed, how it was tested, and "Fixes #67".
```

## On one host

Download the CLI and install as the README's [Try it](../../README.md#try-it) does, with the demo's model, in place of step 1. In place of step 2, put the Qwen3.6-35B-A3B entries from the agents playbook's [Run the demo](agents-with-coder.md#run-the-demo) in demo.yaml's `models` and `engines`, and run the script without `--host`. Steps 3 to 7 are the same.

```bash
./l8s install --model Qwen3.6-35B-A3B
export KUBECONFIG=${XDG_CONFIG_HOME:-$HOME/.config}/l8s/kubeconfig
./l8s status
deploy/coder/demo.sh --distribution k3s --release lemonade
```

The one engine has one slot, so a chat waits while a turn of Claude Code's runs: ask Open WebUI's question first.

## On the CPU

Follow [On one host](#on-one-host) with `--cpu --model Qwen3-0.6B` in place of `--model Qwen3.6-35B-A3B`, and leave demo.yaml as it is. Everything answers, but Qwen3-0.6B is too small for the coding task. CI runs this path on kind, through step 3 and Open WebUI's install, as [CONTRIBUTING.md](../../.github/CONTRIBUTING.md#the-install-steps-as-written) says.

## On Windows

Follow [On the CPU](#on-the-cpu) in Rancher Desktop, as the README's [Try it](../../README.md#try-it) installs it. The install and step 5 have PowerShell commands; run `demo.sh`, with `--distribution rancher-desktop`, and steps 3, 4, 6, and 7 in Git Bash. CI runs the README's Windows steps, `demo.sh`, and the code runner's tests in Rancher Desktop, but not these steps as written. The GPU graphs stay empty. A Windows host can't join GPU hosts, since WSL2 gives pods no GPU.

## The demo's settings

- **Model:** Qwen3.6-35B-A3B, unsloth's UD-Q4_K_XL GGUF with its F16 `mmproj` file, pinned by the chart's [catalog](../../deploy/chart/lemonnetes/catalog.yaml).
- **Engines:** `qwen-1` and `qwen-2`, one on each of two hosts, for keys with no tags, each with a `ctxSize` of 65,536 and `engineParallel` 2, as step 1 sets them.
- **Claude Code:** the release the workspace's [Dockerfile](../../deploy/coder/claude-code/Dockerfile) pins, with answers capped at 8,192 tokens (`max_output_tokens`) and its context (`context_tokens`) at the engine's `ctxSize`, settings that passed 15 of 15 tasks ([findings](../findings.md#through-the-gateway-on-a-strix-halos-gpu-with-claude-codes-answers-capped-qwen36-35b-a3b-passed-15-of-15-tasks-at-each-of-four-settings-and-never-compacted-in-60-runs)).
- **Docs fetcher:** `kubernetes.io`, `helm.sh`, and `docs.github.com`.

## Troubleshooting

**`l8s forward` says another service answers on its port.** K3s's load balancer for a gateway on port 13308 also answers `localhost:13308`. Give `l8s forward --port` another port, and `l8s env --gateway-url https://localhost:<port>/v1` the same one.

## Remove it

In reverse order, remove the dashboard ([Remove it](dashboards.md#remove-it)), Open WebUI (the end of [Connect apps](connect-apps.md#open-webui)), Coder and the workspace ([Uninstall](agents-with-coder.md#uninstall)), and Lemonnetes ([Uninstall](lemonade-on-kubernetes.md#uninstall)).
