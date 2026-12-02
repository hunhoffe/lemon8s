# Run the demo

The demo shows one team's private AI on its own hosts. A person chats in Open WebUI, Claude Code runs a program in the shared code runner and fixes an issue in this repository from a Coder workspace, and a dashboard shows the hosts' GPUs and the gateway's traffic as they work. Every request goes through the gateway, with the person's own key, to Lemonade on the host's GPU, and no cloud model is called.

These steps take bare hosts to the demo: the order of the steps, the model and its settings, the coding task, and what each screen shows. Each step links to the playbook that explains it.

## What you need

- **A Linux host with an AMD GPU,** with what the README's [Try it](../../README.md#try-it) and the agents playbook's [Run the demo](agents-with-coder.md#run-the-demo) need: `curl`, `git`, Docker, Helm, `kubectl`, `jq`, and `openssl`. The model, Qwen3.6-35B-A3B, downloads 23.3 GB.
- **For several hosts,** the hosts and ports that [Run it on several hosts](lemonade-on-kubernetes.md#run-it-on-several-hosts) lists.
- **Without a GPU,** the same steps run on the CPU, as [On the CPU](#on-the-cpu) says, but the coding task needs the GPU's model.

## Set it up

Run these from the repository's root, on the host.

1. Build the `l8s` CLI and the gateway's image, as the README's [Try it](../../README.md#try-it) step 1 does. Then install Lemonnetes with the demo's model, as its step 2 does, and point kubectl and Helm at the cluster, as [Run Lemonade on Kubernetes](lemonade-on-kubernetes.md) says. The install waits for the model's download, whose progress `./l8s logs download -f` shows from another terminal, and `./l8s status` then shows each part ready, or why not:

   ```bash
   ./l8s install --chart deploy/chart/lemonnetes --model Qwen3.6-35B-A3B --gateway-image l8s-gateway:dev --image-archive gateway.tar
   export KUBECONFIG=${XDG_CONFIG_HOME:-$HOME/.config}/l8s/kubeconfig
   ./l8s status
   ```

2. Give Claude Code its engine and workspace. In [demo.yaml](../../deploy/coder/demo.yaml), put the Qwen3.6-35B-A3B entries from the agents playbook's [Run the demo](agents-with-coder.md#run-the-demo) in place of `models` and `engines`: an engine for keys with no tags, with a `ctxSize` of 32,768. Then run the demo's script against the install. It installs Coder, makes ana its first user, gives ana a Lemonnetes User and a key, and creates ana's workspace, `demo`, with Claude Code's answers capped at 4,096 tokens:

   ```bash
   deploy/coder/demo.sh --distribution k3s --release lemonade
   ```

3. Turn on the shared tools. First install agent-sandbox, as [Give keys shared tools](lemonade-on-kubernetes.md#give-keys-shared-tools) step 1 does. Then turn tools on without tags, so the code runner serves keys with no tags, such as ana's:

   ```bash
   helm -n lemonade upgrade lemonade deploy/chart/lemonnetes --reset-then-reuse-values --set tools.enabled=true
   ```

4. Install Open WebUI for ana, as [Connect apps](connect-apps.md#open-webui) steps 1 to 3 do, and make its first account.
5. Install Prometheus and Perses, and turn on the gateway's metrics and the dashboard, as [Install Prometheus and Perses](dashboards.md#install-prometheus-and-perses) does. Then open the dashboard, as [Open it](dashboards.md#open-it) does.
6. Prepare ana's workspace, with the CLIs that demo.sh left in `.demo`, as [Give a person an agent](agents-with-coder.md#give-a-person-an-agent) sets them up. Bring this repository in on a new branch, `chart-pod-annotations`, in place of `my-change`, and set the name and email on the agent's commits, as the agents playbook's [Work on a repository](agents-with-coder.md#work-on-a-repository) steps 1 and 2 do. Then connect Claude Code to the code runner, as the Claude Code line of [Give keys shared tools](lemonade-on-kubernetes.md#give-keys-shared-tools) step 3 says, and check that the checkout passes the chart's tests before the task starts:

   ```bash
   coder ssh demo -- sh -s <<'EOF'
   claude mcp add-json -s user l8s '{"type":"http","url":"https://lemonade.lemonade.svc:13308/mcp","headers":{"Authorization":"Bearer ${L8S_KEY}"}}'
   cd lemonnetes && git status && helm unittest deploy/chart/lemonnetes | grep '^Tests:'
   EOF
   ```

## Record it

Show these screens, in this order:

1. **A terminal on the host:** `./l8s status`, with the host, Lemonade, the gateway, and the `agents` engine all ready.
2. **Open WebUI, signed in:** a question to Qwen3.6-35B-A3B, answered as it streams. Ask it before Claude Code starts: the engine has one slot, as demo.yaml's `engineParallel: 1` sets it, so a chat waits while one of Claude Code's turns runs.
3. **Claude Code, in ana's workspace,** opened in the repository with the key it connects to the code runner with, as [Give keys shared tools](lemonade-on-kubernetes.md#give-keys-shared-tools) step 3 says: `coder ssh -t demo -- 'cd lemonnetes && L8S_KEY=$ANTHROPIC_AUTH_TOKEN claude'`, or the same command after `cd lemonnetes` in the workspace's **Terminal** in the browser. Trust the folder. First ask it to run a program in the code runner, such as "Use the code-runner_run tool to print the SHA-256 of the word lemon with Python", and it shows the program and its output. Then paste [the task](#the-coding-task): it writes the tests, shows them failing, makes the change, runs the chart's checks, commits, and writes the pull request's description.
4. **The dashboard, beside Claude Code,** while it works: **Requests in each engine** and **Time to first token**, for agents and for chat; **Tokens per second**; **GPU busy** and **GPU memory used**; and **Serving's request mix**. The View at the top switches the CPU and memory graphs between **People's work**, Open WebUI, and **Agents' work**, the workspace. [What each graph shows](dashboards.md#what-each-graph-shows) explains each.
5. **A terminal on the host:** the branch and the description taken out of the workspace and reviewed, as [Work on a repository](agents-with-coder.md#work-on-a-repository) step 4 does, with `chart-pod-annotations` in place of `my-change`.

### The coding task

The task is a chart change with tests, which the workspace can check offline. Paste it into Claude Code as it is:

```text
Fix this issue in this repository. The workspace has no internet, so here is its text:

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
4. Run `helm unittest deploy/chart/lemonnetes`, the `helm lint --strict` commands and the two-renders check from CONTRIBUTING.md's chart section (skip the catalog lint, which needs yq, and kubeconform, which needs the internet), and `typos`. All must pass.
5. Commit on the current branch, chart-pod-annotations, with a short message.
6. Write a pull request description to ~/pr.md: what changed, and how it was tested.
```

Review the branch before you push it, as [Work on a repository](agents-with-coder.md#work-on-a-repository) step 4 says, and write the pull request in your own words, as [CONTRIBUTING.md](../../.github/CONTRIBUTING.md#ai-tools) asks.

## On several hosts

The demo serves from several hosts behind the same gateway, with each host a line in the dashboard's host graphs. Set up the hosts, and install the chart on them, as [Run it on several hosts](lemonade-on-kubernetes.md#run-it-on-several-hosts) steps 1 to 6 do, in place of step 1 above, with Qwen3.6-35B-A3B in `models` and each engine's `ctxSize` at 32,768. Then follow steps 3 to 5 above. `demo.sh` expects Lemonade on one host, so run steps 2 and 6, and Claude Code's part of the recording, on a one-host install.

## On the CPU

Without a GPU, the steps run as they are, with two changes: install with `--cpu --model Qwen3-0.6B` in place of `--model Qwen3.6-35B-A3B`, and leave demo.yaml as it is. Everything answers, but Qwen3-0.6B is too small for the coding task, as the agents playbook says. CI runs this path on every pull request, on kind, from step 1 through Open WebUI's answer, with one call to the code runner through `/mcp` and `demo.sh` reaching the gateway from its workspace.

## On Windows

On Windows, Lemonnetes runs on the CPU in Rancher Desktop, as the README's [Try it](../../README.md#try-it) says, so take [On the CPU](#on-the-cpu)'s changes. Steps 1 and 4 work there with their PowerShell commands, and steps 2, 3, 5, and 6 in Git Bash, with `--distribution rancher-desktop` for `demo.sh`. Every pull request runs the README's Windows steps, `demo.sh`, and the code runner's tests in Rancher Desktop, but not this playbook's steps as written. The dashboard's GPU graphs stay empty, and the coding task needs the GPU's model. A Windows host can't join [several hosts](#on-several-hosts) with a GPU, since WSL2 gives pods none.

## Reproducing the recording

- **Lemonnetes:** TODO, the chart's version the recording installed.
- **Lemonade:** TODO, the version that chart's image pins.
- **Hosts:** TODO, how many, and each one's GPU family and Lemonade backend.
- **Model:** Qwen3.6-35B-A3B, unsloth's UD-Q4_K_XL GGUF with its F16 `mmproj` file, pinned by the chart's [catalog](../../deploy/chart/lemonnetes/catalog.yaml).
- **Engine:** one, `agents`, for keys with no tags, with a `ctxSize` of 32,768 and `engineParallel` 1, as demo.yaml sets it.
- **Claude Code:** the release the workspace's [Dockerfile](../../deploy/coder/claude-code/Dockerfile) pins, with each answer capped at 4,096 tokens, the template's `max_output_tokens`, and its context, `context_tokens`, at the engine's `ctxSize`.
- **Recorded:** TODO, the date.

## Remove it

Remove the pieces in the reverse order: the dashboard, as [Remove it](dashboards.md#remove-it) says; Open WebUI, as the end of [Connect apps](connect-apps.md#open-webui) says; Coder and the workspace, as the agents playbook's [Uninstall](agents-with-coder.md#uninstall) says; and Lemonnetes, as [Uninstall](lemonade-on-kubernetes.md#uninstall) says.
