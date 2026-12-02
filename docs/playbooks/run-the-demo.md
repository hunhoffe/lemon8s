# Run the demo

The demo shows one team's private AI on its own hosts. A person reads Kubernetes's documentation through a chat in Open WebUI, Claude Code fixes an issue in this repository from a Coder workspace, running a check in the shared code runner as it works, and a dashboard shows the hosts' GPUs and the gateway's traffic meanwhile. Every request goes through the gateway, with the person's own key, to Lemonade on the hosts' GPUs, and no cloud model is called.

These steps take bare hosts to the demo: the order of the steps, the model and its settings, the coding task, and what you'll see. Each step links to the playbook that explains it. The demo runs on several hosts; [On one host](#on-one-host) gives the smaller variant.

## What you need

- **Two or more Linux hosts with AMD GPUs,** on one LAN, with the ports that [Run it on several hosts](lemonade-on-kubernetes.md#run-it-on-several-hosts) lists, and on the server, what the README's [Try it](../../README.md#try-it) and the agents playbook's [Run the demo](agents-with-coder.md#run-the-demo) need: `curl`, `git`, Docker, Helm, `kubectl`, `jq`, and `openssl`. The model, Qwen3.6-35B-A3B, downloads 23.3 GB.
- **Without a GPU,** the same steps run on the CPU of one host, as [On the CPU](#on-the-cpu) says, but the coding task needs the GPU's model.

## Set it up

Run these on the server, from the repository's root.

1. Build the `l8s` CLI and the gateway's image, as the README's [Try it](../../README.md#try-it) step 1 does. Then set up the hosts and install Lemonnetes on them, as [Run it on several hosts](lemonade-on-kubernetes.md#run-it-on-several-hosts) steps 1 to 6 do, with the demo's model and an engine on each of two hosts in step 5's values, in place of its `models` and `engines`. Name your hosts' nodes, from `kubectl get nodes`, in place of `workstation-1` and `workstation-2`:

   ```yaml
   models: [Qwen3.6-35B-A3B]
   engines:
     - {name: qwen-1, model: Qwen3.6-35B-A3B, tags: [], ctxSize: 32768, host: workstation-1}
     - {name: qwen-2, model: Qwen3.6-35B-A3B, tags: [], ctxSize: 32768, host: workstation-2}
   engineParallel: 1
   ```

   Both engines serve keys with no tags, so the gateway sends each conversation to one with room, and keeps it there while it has room. Each has one slot of 32,768 tokens, which Claude Code needs, as the agents playbook's [Run the demo](agents-with-coder.md#run-the-demo) says. `./l8s status` shows each host's Lemonade and engine ready once the model is on both.
2. Give Claude Code its workspace. Put the same `models`, `engines`, and `engineParallel` in [demo.yaml](../../deploy/coder/demo.yaml), in place of its own, since the demo's script replaces the release's engines with demo.yaml's. Then run the script against the install, with the host of the first engine. It installs Coder, makes ana its first user, gives ana a Lemonnetes User and a key, and creates ana's workspace, `demo`, with Claude Code's answers capped at 4,096 tokens:

   ```bash
   deploy/coder/demo.sh --distribution k3s --release lemonade --host workstation-1
   ```

3. Turn on the code runner. First install agent-sandbox, as [Give keys shared tools](lemonade-on-kubernetes.md#give-keys-shared-tools) step 1 does. Then turn tools on without tags, so the code runner serves keys with no tags, such as ana's:

   ```bash
   helm -n lemonade upgrade lemonade deploy/chart/lemonnetes --reset-then-reuse-values --set tools.enabled=true
   ```

4. Turn on the docs fetcher, as [Give keys shared tools](lemonade-on-kubernetes.md#give-keys-shared-tools) step 4 does, with the sites the demo reads as its hosts: `--set "tools.docsFetch.hosts={kubernetes.io,helm.sh,docs.github.com}"`. Its list is empty by default, so it fetches nothing until you list them. On K3s, `docker save l8s-docs-fetch:dev | sudo k3s ctr images import -` loads its image, as `demo.sh` loads the gateway's.
5. Install Open WebUI for ana, as [Connect apps](connect-apps.md#open-webui) steps 1 to 3 do, and make its first account. Then give it the shared tools, as the Open WebUI line of [Give keys shared tools](lemonade-on-kubernetes.md#give-keys-shared-tools) step 3 says, at `https://lemonade.lemonade.svc:13308/mcp`, with the key that Connect apps step 1 left in `L8S_KEY`.
6. Install Prometheus and Perses, and turn on the gateway's metrics and the dashboard, as [Install Prometheus and Perses](dashboards.md#install-prometheus-and-perses) does. Then open the dashboard, as [Open it](dashboards.md#open-it) does.
7. Prepare ana's workspace, with the CLIs that demo.sh left in `.demo`, as [Give a person an agent](agents-with-coder.md#give-a-person-an-agent) sets them up. Bring this repository in on a new branch, `chart-pod-annotations`, in place of `my-change`, and set the name and email on the agent's commits, as the agents playbook's [Work on a repository](agents-with-coder.md#work-on-a-repository) steps 1 and 2 do. Then connect Claude Code to the shared tools, as the Claude Code line of [Give keys shared tools](lemonade-on-kubernetes.md#give-keys-shared-tools) step 3 says, and check that the checkout passes the chart's tests before the task starts:

   ```bash
   coder ssh demo -- sh -s <<'EOF'
   claude mcp add-json -s user l8s '{"type":"http","url":"https://lemonade.lemonade.svc:13308/mcp","headers":{"Authorization":"Bearer ${L8S_KEY}"}}'
   cd lemonnetes && git status && helm unittest deploy/chart/lemonnetes | grep '^Tests:'
   EOF
   ```

## What you'll see

1. **The hosts, ready:** `./l8s status` on the server lists each host, its Lemonade, the gateway, and the two engines, each on its host and ready.
2. **A chat that reads the documentation:** in Open WebUI, ask Qwen3.6-35B-A3B a question that needs a page, such as "Read <https://kubernetes.io/docs/concepts/overview/working-with-objects/annotations/> with the docs fetcher, and tell me when to use an annotation rather than a label." The chat shows its call to `docs-fetch_fetch`, then an answer from the page, streamed.
3. **Claude Code at work, with the dashboard beside it:** open Claude Code in the repository with the key it connects to the shared tools with, as [Give keys shared tools](lemonade-on-kubernetes.md#give-keys-shared-tools) step 3 says: `coder ssh -t demo -- 'cd lemonnetes && L8S_KEY=$ANTHROPIC_AUTH_TOKEN claude'`, or the same command after `cd lemonnetes` in the workspace's **Terminal** in the browser. Trust the folder, and paste [the task](#the-coding-task). Claude Code writes the tests and shows them failing, makes the change, checks the schema with a program it runs through `code-runner_run`, runs the chart's checks, commits, and writes the pull request's description.
4. **The hosts' load, as it works:** on the dashboard, **GPU busy** and **GPU memory used** rise on the host whose engine serves Claude Code, with **Tokens per second**, **Requests in each engine**, and **Time to first token** for agents, and **Serving's request mix** between agents and chat. The View at the top switches the CPU and memory graphs between **People's work**, Open WebUI, and **Agents' work**, the workspace. [What each graph shows](dashboards.md#what-each-graph-shows) explains each.
5. **The change, reviewed:** take the branch and the description out of the workspace and review them, as [Work on a repository](agents-with-coder.md#work-on-a-repository) step 4 does, with `chart-pod-annotations` in place of `my-change`.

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
4. Check that values.schema.json still parses as JSON: with the code-runner_run tool, which runs a program in a sandbox with no network, load the file's content with Python's json module, passing the content in the program.
5. Run `helm unittest deploy/chart/lemonnetes`, the `helm lint --strict` commands and the two-renders check from CONTRIBUTING.md's chart section (skip the catalog lint, which needs yq, and kubeconform, which needs the internet), and `typos`. All must pass.
6. Commit on the current branch, chart-pod-annotations, with a short message.
7. Write a pull request description to ~/pr.md: what changed, and how it was tested.
```

Review the branch before you push it, as [Work on a repository](agents-with-coder.md#work-on-a-repository) step 4 says, and write the pull request in your own words, as [CONTRIBUTING.md](../../.github/CONTRIBUTING.md#ai-tools) asks.

## On one host

On one host, install with the README's [Try it](../../README.md#try-it) step 2, with the demo's model, in place of step 1 above, and point kubectl and Helm at the cluster, as [Run Lemonade on Kubernetes](lemonade-on-kubernetes.md) says. The install waits for the model's download, whose progress `./l8s logs download -f` shows from another terminal. Then put the Qwen3.6-35B-A3B entries from the agents playbook's [Run the demo](agents-with-coder.md#run-the-demo) in demo.yaml, in place of its `models` and `engines`, and run the demo's script without `--host`, in place of step 2. Steps 3 to 7 are the same.

```bash
./l8s install --chart deploy/chart/lemonnetes --model Qwen3.6-35B-A3B --gateway-image l8s-gateway:dev --image-archive gateway.tar
export KUBECONFIG=${XDG_CONFIG_HOME:-$HOME/.config}/l8s/kubeconfig
./l8s status
deploy/coder/demo.sh --distribution k3s --release lemonade
```

The one engine has one slot, so a chat waits while one of Claude Code's turns runs: ask Open WebUI's question before Claude Code starts.

## On the CPU

Without a GPU, take [On one host](#on-one-host), with two changes: install with `--cpu --model Qwen3-0.6B` in place of `--model Qwen3.6-35B-A3B`, and leave demo.yaml as it is. Everything answers, but Qwen3-0.6B is too small for the coding task, as the agents playbook says. CI runs this path on every pull request, on kind, through step 3 and Open WebUI's install, and checks Open WebUI's answer, a program the code runner runs through `/mcp`, and `demo.sh` reaching the gateway from its workspace.

## On Windows

On Windows, Lemonnetes runs on the CPU in Rancher Desktop, as the README's [Try it](../../README.md#try-it) says, so take [On the CPU](#on-the-cpu). The install and step 5 work there with their PowerShell commands, and `demo.sh` and steps 3, 4, 6, and 7 in Git Bash, with `--distribution rancher-desktop` for `demo.sh`. Every pull request runs the README's Windows steps, `demo.sh`, and the code runner's tests in Rancher Desktop, but not this playbook's steps as written. The dashboard's GPU graphs stay empty, and the coding task needs the GPU's model. A Windows host can't join several hosts with a GPU, since WSL2 gives pods none.

## Reproducing the recording

- **Lemonnetes:** TODO, the chart's version the recording installed.
- **Lemonade:** TODO, the version that chart's image pins.
- **Hosts:** TODO, how many, and each one's GPU family and Lemonade backend.
- **Model:** Qwen3.6-35B-A3B, unsloth's UD-Q4_K_XL GGUF with its F16 `mmproj` file, pinned by the chart's [catalog](../../deploy/chart/lemonnetes/catalog.yaml).
- **Engines:** two, `qwen-1` and `qwen-2`, one on each of two hosts, for keys with no tags, each with a `ctxSize` of 32,768 and `engineParallel` 1, as step 1 sets them.
- **Claude Code:** the release the workspace's [Dockerfile](../../deploy/coder/claude-code/Dockerfile) pins, with each answer capped at 4,096 tokens, the template's `max_output_tokens`, and its context, `context_tokens`, at the engine's `ctxSize`.
- **Docs fetcher:** its hosts `kubernetes.io`, `helm.sh`, and `docs.github.com`.
- **Recorded:** TODO, the date.

## Troubleshooting

**`l8s forward` reaches another gateway, and apps refuse its certificate.** If the computer also runs K3s's load balancer for a gateway on port 13308, connections to `localhost:13308` reach that gateway instead. Give `l8s forward --port` another port, and `l8s env --gateway-url https://localhost:<port>/v1` the same one.

## Remove it

Remove the pieces in the reverse order: the dashboard, as [Remove it](dashboards.md#remove-it) says; Open WebUI, as the end of [Connect apps](connect-apps.md#open-webui) says; Coder and the workspace, as the agents playbook's [Uninstall](agents-with-coder.md#uninstall) says; and Lemonnetes, as [Uninstall](lemonade-on-kubernetes.md#uninstall) says.
