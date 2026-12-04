# Host agents with Coder

Lemonnetes can host each person's AI agent on the cluster, with the sandbox it works in, so the agent's calls to a model go only to your own engines. [Coder](https://coder.com), an open-source platform for development workspaces, runs the sandboxes: each person gets a workspace, a pod with [Claude Code](https://code.claude.com) and a home folder that stays across restarts, which they open in the browser or over SSH. Claude Code sends every request to the Lemonnetes gateway, with the person's own key, and the gateway sends it to the engine for that key's tags. The files are in [deploy/coder](../../deploy/coder).

## What it gives a team

```mermaid
flowchart LR
  person["A person, in the browser or with coder ssh"] --> coder["Coder"]
  coder -->|"starts and connects to"| workspace["Their workspace in the agents namespace: Claude Code, non-root, no Kubernetes token"]
  workspace -->|"HTTPS, with their key"| gateway["Lemonnetes gateway"]
  gateway --> lemonade["Lemonade and its engines"]
  workspace -.-x|"blocked"| other["The internet, Lemonade directly, other pods"]
```

- **An agent per person, on the cluster:** each workspace runs under restricted Pod Security, as uid 1000, with no capabilities, no Kubernetes API token, and limits of 2 CPUs and 2 GiB of memory.
- **Their own key and tags:** the agent reaches models only through the gateway, with the person's key, so each conversation stays on the engine for its tags, as the [gateway](lemonade-on-kubernetes.md#give-each-person-a-key) does for any app.
- **A closed network:** a NetworkPolicy lets workspaces reach cluster DNS, Coder, and the gateway, and nothing else, not even Lemonade directly. Nothing reaches into a workspace except through Coder.

## Run the demo

The demo takes a host with one of the Kubernetes distributions that the playbook's [Run it on other distributions](lemonade-on-kubernetes.md#run-it-on-other-distributions) lists, or Windows with Rancher Desktop, to Claude Code answering through the gateway in a Coder workspace. [demo.sh](../../deploy/coder/demo.sh) runs every step, and CI runs the same script on every distribution and on Windows, with a small workspace of its own in place of Claude Code's.

You need `kubectl`, [Helm](https://helm.sh/docs/intro/install/), [jq](https://jqlang.org/download/), `curl`, and `openssl`, and to build the images, Docker on Linux, or Rancher Desktop's `nerdctl` on Windows, where you run the script in Git Bash. On kind and minikube, their own CLI loads the images; on K3s, RKE2, kubeadm, and k0s, `sudo` does. Run the script from a clone of the repository at the release's tag, so that it installs the release's chart:

```bash
git clone --branch v0.1.0-alpha https://github.com/lemonade-sdk/lemonnetes && cd lemonnetes
deploy/coder/demo.sh --distribution k3s
```

Give `--distribution` your distribution: `k3s`, `rke2`, `kubeadm`, `k0s`, `kind`, `minikube`, `k3d`, or `rancher-desktop`. `--release` names the Lemonnetes release the demo installs or adds its gateway and engine to, `lemonade` by default, and the script changes an existing release it didn't install only when you name it there. `--namespace` names that release's namespace, `lemonade` by default. On a release with [several hosts](lemonade-on-kubernetes.md#run-it-on-several-hosts), the agents' engine runs on the host `--host` names, the first of the release's hosts by default; as on one host, it replaces the release's engines. The script keeps its files in `.demo`, the CLIs and the Coder password included, so only you should read them. It can run again after a failure, and continues from what's there. It:

1. Builds the gateway's image, the `l8s` CLI, and the workspace's image from the clone, as CI does, and loads the images into the cluster. Claude Code's license doesn't allow others to redistribute it, so Lemonnetes never publishes an image with it: the [Dockerfile](../../deploy/coder/claude-code/Dockerfile) downloads Claude Code from npm and checks its SHA-256 when you build.
2. Installs Lemonnetes with its gateway, or adds the gateway to the README's install when you pass `--release lemonade`, with the model and engine in [demo.yaml](../../deploy/coder/demo.yaml): Qwen3-0.6B, small enough for any host's CPU, and an engine for keys with no tags. Without an install, it installs Lemonnetes on the CPU; for a GPU, install Lemonnetes as the README does first. It replaces the install's models and engines with the demo's, so run it on a test cluster, or before you declare your own.
3. Installs PostgreSQL, the `agents` namespace with its NetworkPolicy, and Coder 2.40.0 from its own chart, checked by its SHA-256. [postgres.yaml](../../deploy/coder/postgres.yaml) is one PostgreSQL pod with a 1 GiB volume, for trying it out; for a team, use a managed database or one run by an operator such as [CloudNativePG](https://cloudnative-pg.io), with backups, and put its address in the `coder-db` Secret's `url`.
4. Copies the gateway's certificate into the `agents` namespace, for workspaces to trust, and gives ana a Lemonnetes User.
5. Forwards Coder to a free port on 127.0.0.1 that `kubectl` picks and holds, where no other program can answer in Coder's place, downloads Coder's CLI from Coder through the Kubernetes API, makes ana Coder's first user, who administers it, issues ana's key straight into the Secret ana's workspaces read, named for ana's Coder user ID, and pushes the [template](../../deploy/coder/template/main.tf) with the gateway's address, the engine's model, and its context, `ctxSize`. Claude Code doesn't know a local model's context: without the template's `context_tokens`, it assumes 1,000,000 tokens.
6. Creates ana's workspace, `demo`, asks Claude Code to reply "pong", and checks that the workspace reaches the gateway, but not the internet or Lemonade's pod.

Then sign in to Coder's dashboard, at the address the script prints, as `ana@example.com`, with the password in `.demo/coder-password`, and open Claude Code in the `demo` workspace. The port-forward runs in the background until the host restarts or you end it. Each run of the script starts a new one, on a new port, and adds its process ID to `.demo/port-forward.pid`. To reach the dashboard from another computer, forward the port over SSH, as the playbook's [Run it without the gateway](lemonade-on-kubernetes.md#run-it-without-the-gateway) does for Lemonade. To serve it to a team, give Coder an HTTPS address of its own, as Coder's [Kubernetes guide](https://coder.com/docs/install/kubernetes) shows.

Qwen3-0.6B answers, but it's too small for real work. On a host with a GPU, use Qwen3.6-35B-A3B: on a Strix Halo's GPU, it passed 15 of 15 small Claude Code tasks, as many as any of the five models measured ([findings](../findings.md#on-a-strix-halos-gpu-qwen36-35b-a3b-and-gpt-oss-120b-each-passed-15-of-15-claude-code-tasks-and-recalled-a-planted-code-after-compaction)). gpt-oss-120b also passed 15 of 15, but loaded, it left 3.0 GiB of the 62.5 GiB of GTT free for anything else on the host, so Qwen3.6-35B-A3B stays the recommendation. Install Lemonnetes on the GPU as the README does, then put these entries in place of `models` and `engines` in `demo.yaml`, and run the script again with `--release lemonade`, which downloads the model's 23.3 GB within its 30-minute timeout:

```yaml
models:
  - name: Qwen3.6-35B-A3B
    recipe: llamacpp
    checkpoints:
      main:
        checkpoint: unsloth/Qwen3.6-35B-A3B-GGUF:Qwen3.6-35B-A3B-UD-Q4_K_XL.gguf
        files:
          Qwen3.6-35B-A3B-UD-Q4_K_XL.gguf: "707a55a8a4397ecde44de0c499d3e68c1ad1d240d1da65826b4949d1043f4450"
      mmproj:
        checkpoint: unsloth/Qwen3.6-35B-A3B-GGUF:mmproj-F16.gguf
        files:
          mmproj-F16.gguf: "8971ee4f331ff0a4c609374f32984b3d4e6dc086c0aa35f1d637fad1829e887f"
engines:
  - name: agents
    model: Qwen3.6-35B-A3B
    tags: []
    ctxSize: 32768
```

`demo.yaml` keeps `engineParallel: 1`, one slot, and a slot serves one conversation at a time: while one person's request runs, the gateway holds the others', and answers 429 `engine_busy` to one that waits 30 seconds. For several people, raise it; each slot takes another `ctxSize` of KV cache in the GPU's memory.

For another model, take its pins as [Declare models](lemonade-on-kubernetes.md#declare-models) says. Claude Code's first request holds about 9,500 tokens of its own instructions and tools, so give the engine a `ctxSize` of 32,768 or more. Claude Code keeps room for its answer inside its context, so the template caps each answer at 4,096 tokens, its `max_output_tokens`, beside the context, `context_tokens`. On a Strix Halo's GPU, through the gateway, at 32,768 tokens without the cap, Claude Code compacted in every one of 15 task runs, 12 of them three times, where it stops with "Autocompact is thrashing", and refused some prompts as too long; with the cap, it compacted once, and its next turn answered with a code planted before. Over 15 task runs with the cap, it passed every task and never compacted, at a median of 28.4 seconds a run ([findings](../findings.md#through-the-gateway-on-a-strix-halos-gpu-with-claude-codes-answers-capped-qwen36-35b-a3b-passed-15-of-15-tasks-at-each-of-four-settings-and-never-compacted-in-60-runs)). At 24,576 tokens without the cap, it refused every prompt without sending it. A later turn reuses the engine's prompt cache for the conversation so far, while the conversation holds one of the engine's `engineParallel` slots: on a Strix Halo's CPU, with the demo's engine, Claude Code's first request through the gateway processed 9,459 tokens in 14.8 seconds, and the same request again processed 1. With more people taking turns than the engine has slots, a turn processes its whole conversation again. People with the same tags share the cache, with what that lets them infer, as the [gateway's playbook](lemonade-on-kubernetes.md#give-each-person-a-key) says.

## Give a person an agent

These steps use the CLIs the demo left in `.demo`, from the repository's root, and issue keys as `demo.sh` does, acting as `l8s-demo` in `l8s:operators`, which needs the right to impersonate that group, as the playbook's [gateway steps](lemonade-on-kubernetes.md#give-each-person-a-key) say:

```bash
export CODER_CONFIG_DIR=$PWD/.demo/coder-config CODER_USE_KEYRING=false PATH=$PWD/.demo/bin:$PATH
export L8S_AS=l8s-demo L8S_AS_GROUPS=l8s:operators
```

1. Add them to Coder, in the dashboard's **Admin settings**, **Users**, or with `coder users create --username lee --email lee@example.com`, which prints their password.
2. Give them a Lemonnetes User, with the tags they're cleared for, as the playbook's [gateway steps](lemonade-on-kubernetes.md#give-each-person-a-key) do, then issue their key straight into the Secret their workspaces read, named for their Coder user ID, which stays theirs when usernames change:

   ```bash
   id=$(coder users show lee -o json | jq -b -r .id)
   l8s key create --user lee --expires 30d |
     kubectl -n agents create secret generic "l8s-key-$id" --from-file=key=/dev/stdin
   ```

   The key goes through a pipe, so it never shows in a process list as an argument would. On Windows, where kubectl can't open `/dev/stdin`, `demo.sh` shows a way that works everywhere.

   Add `--label` with tags to give the key tags, as long as an engine serves the template's model for exactly those tags.
3. They create a workspace from the `claude-code` template, in the dashboard or with `coder create --template claude-code <name>`.

A key lasts at most `sessions.maxLifetimeDays`, 30 days by default. To give them a new one, delete their Secret, issue a key into it again, and restart their workspaces. To take an agent's access away, close its key, then delete the Secret:

```bash
id=$(coder users show lee -o json | jq -b -r .id)
kubectl -n agents get secret "l8s-key-$id" -o jsonpath='{.data.key}' | base64 -d | l8s key close
kubectl -n agents delete secret "l8s-key-$id"
```

When the gateway's certificate changes, as the playbook's gateway step 3 says, copy it into the `l8s-ca` ConfigMap again, as `demo.sh` does, and restart the workspaces.

## Open Claude Code

- **In the browser:** the workspace's **Claude Code** button opens it in a terminal in the browser, and **Terminal** opens a shell.
- **From a terminal:** `coder ssh -t demo -- claude`, or `coder ssh demo` and then `claude`. A question for one answer: `coder ssh demo -- 'claude -p "<question>"'`.
- **The first time,** Claude Code asks for a text style, shows its security notes, and asks whether you trust the folder. In the home folder, the answer lasts only that session; in a project's folder, Claude Code keeps it.
- **Code in and out:** workspaces can't reach the internet, so they can't clone from GitHub; [Work on a repository](#work-on-a-repository) brings a repository in and the agent's commits out. To let workspaces reach a Git server of your own, add its address to the egress of the NetworkPolicy in [agents.yaml](../../deploy/coder/agents.yaml).
- **Tools:** the image carries Claude Code on a minimal Debian, with `git`, `curl`, `python3` with `pytest`, which agents' coding tasks commonly run, but no `pip`, and the tools for Lemonnetes's own chart checks that work offline: Helm, its helm-unittest plugin, and typos. CI runs the chart's unit tests in the image, without Claude Code, so they keep working there. Markdown and link checks and the schema check, which needs the internet for its schemas, run in CI. Add the tools your projects need to the image's [Dockerfile](../../deploy/coder/claude-code/Dockerfile), since a workspace can't install them without the internet.

## Work on a repository

A workspace can't reach GitHub, so bring a repository in from a clone on your computer, and take the agent's commits out the same way, with Git over `coder ssh`. The workspace holds an ordinary checkout, and you push its branch with your own credentials, which never enter the workspace. These steps bring Lemonnetes's `main` into `demo` on a new branch, `my-change`, from your clone's root, after the `export` in [Give a person an agent](#give-a-person-an-agent):

1. Make the repository in the workspace, and send it `main` and the new branch. With `GIT_SSH_COMMAND`, Git runs `coder ssh` in place of `ssh`, so `demo:lemonnetes` is the folder `lemonnetes` in `demo`:

   ```bash
   coder ssh demo -- 'git init -q -b my-change lemonnetes && git -C lemonnetes config receive.denyCurrentBranch updateInstead'
   GIT_SSH_COMMAND="coder ssh" GIT_SSH_VARIANT=simple git push demo:lemonnetes main main:my-change
   ```

2. The agent's commits carry the name and email of your Coder account. To use others, such as the ones your pushes use, set the workspace's parameters, which restarts it: `coder restart demo --yes --always-prompt --parameter "git_name=Ana Example" --parameter git_email=ana@example.com`. Pass both values: without `--always-prompt`, Coder's CLI 2.40.0 keeps the values from the last start instead, and with it, the CLI asks for any value left out, offering the default.
3. Open Claude Code in the repository, with `coder ssh -t demo -- 'cd lemonnetes && claude'`, and give it the task. It can't reach the issue tracker, so paste the issue's text into the prompt, and ask for what you'd ask of a person, such as:

   ```text
   Fix this issue: <the issue's text>
   First write tests that fail without the fix, and run them. Then make the change, and run the chart's checks from
   .github/CONTRIBUTING.md that work offline here: helm lint, helm unittest, and typos. Commit on this branch, and
   write a pull request description to ~/pr.md.
   ```

4. Take the branch and the description out, and review them:

   ```bash
   GIT_SSH_COMMAND="coder ssh" GIT_SSH_VARIANT=simple git fetch demo:lemonnetes my-change:my-change
   coder ssh demo -- cat pr.md > .demo/pr.md
   git log -p main..my-change
   ```

   Read its changes to `.github/` closely before you push, since a workflow it adds or changes runs with the repository's secrets once it's there, or push to a fork first. Then push the branch and open the pull request as you would your own, in your own words, as [CONTRIBUTING.md](../../.github/CONTRIBUTING.md#ai-tools) asks.

## Add another agent

An agent is an image and the variables that point it at the gateway. Build its image as [deploy/coder/claude-code](../../deploy/coder/claude-code/Dockerfile) does, with a user whose uid is 1000 and whose home is `/home/coder`. An agent that speaks OpenAI's API takes the gateway's `/v1/chat/completions` or `/v1/responses` at `https://lemonade.lemonade.svc:13308/v1`, with the key from the same Secret, and the CA from `/etc/l8s/ca.crt` the way that agent takes one, for the gateway only. Codex CLI, as of rust-v0.172.0, takes only the Responses API. The network blocks update checks, such as OpenClaw's `update.checkOnStart`, so turn them off. Then either:

- **A template of its own:** copy [deploy/coder/template](../../deploy/coder/template) with the new image and variables, and push it under another name; each person picks one when they create a workspace.
- **One image with both:** build an image with both agents, and add a `coder_app` for the new one to the template, beside Claude Code's.

Coder's registry modules that install an agent when the workspace starts need the internet, which workspaces can't reach, so build agents into the image instead.

## Risks

- **Anthropic doesn't support it:** Claude Code's documentation says that Anthropic [doesn't support routing Claude Code to non-Claude models through any gateway](https://code.claude.com/docs/en/llm-gateway), which is what this does. A new release of Claude Code may send or expect something that breaks it, so the image pins one release, 2.1.334, and moves to another only when you change it.
- **Anthropic's terms set conditions:** Anthropic's [Legal and compliance](https://code.claude.com/docs/en/legal-and-compliance) page sets conditions for running Claude Code in hosted sandboxes or other agent infrastructure, such as running the binary unmodified, as the Dockerfile does. Check that your use meets them before you offer it to your team.
- **Agents share the host's kernel:** workspaces are plain containers, without root or capabilities, so a kernel exploit could escape one. They don't run in a user namespace either: the Terraform Kubernetes provider can't set `hostUsers: false` yet ([hashicorp/terraform-provider-kubernetes#2818](https://github.com/hashicorp/terraform-provider-kubernetes/issues/2818)).
- **The person's key sits in the workspace's environment:** the agent, and anything it runs, can read it and use it from the workspace, though only to reach the gateway with that key's tags. Anyone who can read Secrets in `agents`, or create a pod or a Deployment there, can read every person's key, and so can Coder's owners, who can open anyone's workspace unless `CODER_DISABLE_OWNER_WORKSPACE_ACCESS` is set. Coder's own token for the workspace is in its environment too; the template limits it, so it can't fetch the person's Git SSH key or tokens from Coder.
- **Claude Code's token counts read 0:** Lemonade's Messages API reports no usage, so the counts Claude Code shows are 0. It estimates its context itself, though: with `CLAUDE_CODE_MAX_CONTEXT_TOKENS` set to the engine's context, it refused an over-long prompt and started compacting on its own. The 0.6B test model returned an empty summary when it compacted. On a Strix Halo's GPU, Qwen3.6-35B-A3B's summaries kept a code planted in the first file it read, and after compacting, it answered with that code from memory; Qwen3-Coder-30B-A3B kept it in 1 of 2 summaries and, asked for it, gave no answer, as [findings](../findings.md#on-a-strix-halos-gpu-qwen36-35b-a3b-and-gpt-oss-120b-each-passed-15-of-15-claude-code-tasks-and-recalled-a-planted-code-after-compaction) shows.
- **Some models worked outside the project:** on a Strix Halo's GPU, Qwen3-Coder-30B-A3B in 1 of 15 runs, and Qwen3-30B-A3B-Instruct-2507 in 5, opened or wrote files under the home folder instead of in the repository Claude Code was started in, then reported success; Qwen3.6-35B-A3B did so in none. There, the home folder and the repository were separate directories. In a workspace, projects sit inside the home folder, and that wasn't tested.
- **A closed key's current answer finishes:** closing a key refuses its new requests at once, but an answer already streaming runs to its end, as the playbook's gateway section says.
- **The home folder's size isn't enforced** on K3s's default storage, as for Lemonade's models, so an agent can fill the host's disk.

## Uninstall

`helm -n coder uninstall coder`, then `kubectl delete namespace coder agents`, removes Coder, its database, and every workspace, with their volumes, keys, and CA. The keys still work at the gateway until you close them, or delete their Users. End the port-forwards to Coder, one per run of the script, whose process IDs are in `.demo/port-forward.pid`: an ID whose port-forward already ended may belong to another program by now, so check that it's `kubectl` first. Then remove `.demo`. The playbook's [Uninstall](lemonade-on-kubernetes.md#uninstall) removes Lemonnetes.

## Troubleshooting

**A workspace never connects.** `kubectl -n agents describe pod` shows why. `CreateContainerConfigError`, with `secret "l8s-key-<id>" not found` among its events, means the person whose Coder user ID that is has no key yet: issue one, as in [Give a person an agent](#give-a-person-an-agent). `ErrImagePull` or `ImagePullBackOff` means the image isn't on the node: run the demo's script again with your distribution. `FailedScheduling`, with `Insufficient cpu` or `Insufficient memory`, means the node has no room left for it: `kubectl describe node` shows what its pods request. `demo.sh` waits 5 minutes for the agent, then shows the pod.

**`demo.sh` stops.** The lines before it say which step failed: fix that, and run the script again, which continues from what's there.

**Claude Code says "SSL certificate verification failed".** The `l8s-ca` ConfigMap is missing or holds an old certificate. Copy the certificate into it again, as `demo.sh` does, and restart the workspace.

**Claude Code says "Not logged in · Please run /login".** The gateway refused the key, with a 401: it was closed or expired, or its User was deleted. Claude Code retries for about three minutes before it says so. Issue a new key into the person's Secret, as in [Give a person an agent](#give-a-person-an-agent), and restart their workspace.

**Claude Code says "Failed to authenticate. API Error: 403 no_deployment_for_label: this key may not use that model".** No engine serves the template's model for exactly the key's tags: add one, or issue a key with an engine's tags.

**Claude Code reports another API error.** The gateway refused the request, and the error's code says why, as the playbook's [Troubleshooting](lemonade-on-kubernetes.md#troubleshooting) table explains.
