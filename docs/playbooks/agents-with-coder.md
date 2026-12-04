# Host agents with Coder

[Coder](https://coder.com), an open-source platform for development workspaces, gives each person a workspace on the cluster: a pod with [Claude Code](https://code.claude.com) and a persistent home folder, opened in the browser or over SSH. Claude Code calls models only through the gateway, with the person's key, so each conversation stays on the engine for that key's tags. The files are in [deploy/coder](../../deploy/coder).

## What it gives a team

```mermaid
flowchart LR
  person["A person, in the browser or with coder ssh"] --> coder["Coder"]
  coder -->|"starts and connects to"| workspace["Their workspace in the agents namespace: Claude Code, non-root, no Kubernetes token"]
  workspace -->|"HTTPS, with their key"| gateway["Lemonnetes gateway"]
  gateway --> lemonade["Lemonade and its engines"]
  workspace -.-x|"blocked"| other["The internet, Lemonade directly, other pods"]
```

Each workspace runs under restricted Pod Security, as uid 1000, with no capabilities and limits of 2 CPUs and 2 GiB of memory. It reaches only cluster DNS, Coder, and the gateway; nothing reaches it except through Coder.

## Run the demo

[demo.sh](../../deploy/coder/demo.sh) takes a host with a distribution that [Run it on other distributions](other-distributions.md) lists, or Windows with Rancher Desktop, to Claude Code answering through the gateway in a Coder workspace. CI runs it on every distribution and on Windows, with a small workspace of its own in place of Claude Code's.

You need `kubectl`, [Helm](https://helm.sh/docs/intro/install/), [jq](https://jqlang.org/download/), `curl`, and `openssl`, and Docker on Linux, or Rancher Desktop's `nerdctl` on Windows, where the script runs in Git Bash. On kind and minikube, their own CLI loads the images; on K3s, RKE2, kubeadm, and k0s, `sudo` does. Run the script from a clone of the repository at the release's tag, so that it installs the release's chart:

```bash
git clone --branch v0.1.0-alpha https://github.com/lemonade-sdk/lemonnetes && cd lemonnetes
deploy/coder/demo.sh --distribution k3s
```

- **`--distribution`:** `k3s`, `rke2`, `kubeadm`, `k0s`, `kind`, `minikube`, `k3d`, or `rancher-desktop`.
- **`--release`:** the release the demo installs, or adds its gateway and engine to, `lemonade` by default. The script changes a release it didn't install only when you name it here.
- **`--namespace`:** that release's namespace, `lemonade` by default.
- **`--host`:** on [several hosts](several-hosts.md), the agents' engine's host, the release's first by default.

The script keeps its files, the CLIs and Coder's password included, in `.demo`, which only you should read. After a failure, run it again; it continues from what's there. It:

1. Builds the gateway's image, the `l8s` CLI, and the workspace's image, and loads the images into the cluster. Claude Code's license bars redistribution, so its [Dockerfile](../../deploy/coder/claude-code/Dockerfile) downloads it from npm and checks its SHA-256 when you build.
2. Installs Lemonnetes on the CPU, or adds the gateway to the README's install with `--release lemonade`, with [demo.yaml](../../deploy/coder/demo.yaml)'s Qwen3-0.6B and an engine for keys with no tags. It replaces the install's models and engines, so run it on a test cluster, or before you declare your own. For a GPU, install Lemonnetes as the README does first.
3. Installs PostgreSQL, the `agents` namespace with its NetworkPolicy, and Coder 2.40.0 from its chart, checked by its SHA-256. [postgres.yaml](../../deploy/coder/postgres.yaml) is one pod with a 1 GiB volume, for trying it out; for a team, put a managed or operator-run database, such as [CloudNativePG](https://cloudnative-pg.io)'s, with backups, in the `coder-db` Secret's `url`.
4. Copies the gateway's certificate into `agents` for workspaces to trust, and gives ana a Lemonnetes User.
5. Forwards Coder to a free port on 127.0.0.1 that `kubectl` holds, so no other program can answer in Coder's place. It downloads Coder's CLI through the Kubernetes API, makes ana Coder's first user and admin, and issues ana's key into the Secret named for ana's Coder user ID. It pushes the [template](../../deploy/coder/template/main.tf) with the gateway's address, the model, and the engine's `ctxSize` as `context_tokens`, without which Claude Code assumes 1,000,000 tokens.
6. Creates ana's workspace, `demo`, asks Claude Code to reply "pong", and checks that the workspace reaches the gateway, but not the internet or Lemonade's pod.

Then sign in to Coder at the address the script prints, as `ana@example.com`, with the password in `.demo/coder-password`, and open Claude Code in `demo`. Each run starts a background port-forward, which lasts until the host restarts or you end it, and adds its process ID to `.demo/port-forward.pid`. From another computer, forward the port over SSH, as [Run it without the gateway](lemonade-on-kubernetes.md#run-it-without-the-gateway) does. To serve Coder to a team, give it its own HTTPS address, as Coder's [Kubernetes guide](https://coder.com/docs/install/kubernetes) shows.

Qwen3-0.6B is too small for real work. On a GPU, use Qwen3.6-35B-A3B: on a Strix Halo's GPU, it passed 15 of 15 small Claude Code tasks, as did gpt-oss-120b, which left only 3.0 GiB of the 62.5 GiB of GTT free ([findings](../findings.md#on-a-strix-halos-gpu-qwen36-35b-a3b-and-gpt-oss-120b-each-passed-15-of-15-claude-code-tasks-and-recalled-a-planted-code-after-compaction)). Install Lemonnetes on the GPU as the README does, put these entries in place of `demo.yaml`'s `models` and `engines`, and run the script again with `--release lemonade`, which downloads the model's 23.3 GB within its 30-minute timeout:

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

- **Slots:** `demo.yaml` keeps `engineParallel: 1`, one conversation at a time. The gateway holds other requests, and refuses one that waits 30 seconds with 429 `engine_busy`. For several people, raise it; each slot takes another `ctxSize` of KV cache in the GPU's memory.
- **Another model:** take its pins as [Declare models](models.md#declare-models) says. Claude Code's first request holds about 9,500 tokens of its own instructions and tools, so give the engine a `ctxSize` of 32,768 or more.
- **The answer cap:** Claude Code keeps room for its answer inside its context, so the template caps each answer at 4,096 tokens, its `max_output_tokens`. On a Strix Halo's GPU at 32,768 tokens, without the cap, Claude Code compacted in all 15 task runs, 12 of them three times, where it stops with "Autocompact is thrashing"; with it, it passed all 15 and never compacted, at a median of 28.4 seconds a run ([findings](../findings.md#through-the-gateway-on-a-strix-halos-gpu-with-claude-codes-answers-capped-qwen36-35b-a3b-passed-15-of-15-tasks-at-each-of-four-settings-and-never-compacted-in-60-runs)).
- **The prompt cache:** a turn reuses the engine's cache while the conversation holds a slot: on a Strix Halo's CPU, a repeat of Claude Code's first request reused 9,459 tokens, cutting its first token from 10.150 s to 0.041 s ([findings](../findings.md#coder-hosted-claude-code-in-a-restricted-container-with-no-lemonnetes-code-and-the-shared-prompt-cache-cut-a-repeated-calls-first-token-from-10150-s-to-0041-s)). With more people taking turns than slots, a turn processes its whole conversation again. People with the same tags share the cache, with what that lets them infer, as [Give each person a key](lemonade-on-kubernetes.md#give-each-person-a-key) says.

## Give a person an agent

From the repository's root, with the CLIs in `.demo`, issue keys as `demo.sh` does: as `l8s-demo` in `l8s:operators`, which needs the right to impersonate that group:

```bash
export CODER_CONFIG_DIR=$PWD/.demo/coder-config CODER_USE_KEYRING=false PATH=$PWD/.demo/bin:$PATH
export L8S_AS=l8s-demo L8S_AS_GROUPS=l8s:operators
```

1. Add them to Coder, in the dashboard's **Admin settings**, **Users**, or with `coder users create --username lee --email lee@example.com`, which prints their password.
2. Give them a Lemonnetes User with the tags they're cleared for, as [Give each person a key](lemonade-on-kubernetes.md#give-each-person-a-key) does, and issue their key into the Secret named for their Coder user ID, which survives a username change:

   ```bash
   id=$(coder users show lee -o json | jq -b -r .id)
   l8s key create --user lee --expires 30d |
     kubectl -n agents create secret generic "l8s-key-$id" --from-file=key=/dev/stdin
   ```

   The pipe keeps the key out of the process list. On Windows, where kubectl can't open `/dev/stdin`, `demo.sh` shows a way that works everywhere. To give the key tags, add `--label`; an engine must serve the template's model for exactly those tags.
3. They create a workspace from the `claude-code` template, in the dashboard or with `coder create --template claude-code <name>`.

A key lasts at most `sessions.maxLifetimeDays`, 30 days by default. To renew it, delete their Secret, issue a key into it again, and restart their workspaces. To take an agent's access away, close its key, then delete the Secret:

```bash
id=$(coder users show lee -o json | jq -b -r .id)
kubectl -n agents get secret "l8s-key-$id" -o jsonpath='{.data.key}' | base64 -d | l8s key close
kubectl -n agents delete secret "l8s-key-$id"
```

When the gateway's certificate changes, copy it into the `l8s-ca` ConfigMap again, as `demo.sh` does, and restart the workspaces.

## Open Claude Code

- **In the browser:** the workspace's **Claude Code** button opens it in a browser terminal; **Terminal** opens a shell.
- **From a terminal:** `coder ssh -t demo -- claude`, or `coder ssh demo` and then `claude`. For one answer: `coder ssh demo -- 'claude -p "<question>"'`.
- **The first time,** Claude Code asks for a text style and whether you trust the folder. It keeps the answer for a project's folder, but for the home folder only that session.
- **Code in and out:** workspaces can't reach the internet; [Work on a repository](#work-on-a-repository) brings code in and out. To let them reach your own Git server, add its address to the NetworkPolicy's egress in [agents.yaml](../../deploy/coder/agents.yaml).
- **Tools:** the image carries Claude Code on a minimal Debian, with `git`, `curl`, `python3` with `pytest` but no `pip`, and Lemonnetes's offline chart checks: Helm, helm-unittest, and typos, at CI's versions. Add the tools your projects need to the [Dockerfile](../../deploy/coder/claude-code/Dockerfile), since a workspace can't install them.

## Work on a repository

Git over `coder ssh` brings a repository in from your clone and the agent's commits out; you push with your own credentials, which never enter the workspace. From your clone's root, after the `export` in [Give a person an agent](#give-a-person-an-agent), these steps bring Lemonnetes's `main` into `demo` on a new branch, `my-change`:

1. Make the repository in the workspace, and send it `main` and the new branch. With `GIT_SSH_COMMAND`, Git runs `coder ssh` in place of `ssh`, so `demo:lemonnetes` is the folder `lemonnetes` in `demo`:

   ```bash
   coder ssh demo -- 'git init -q -b my-change lemonnetes && git -C lemonnetes config receive.denyCurrentBranch updateInstead'
   GIT_SSH_COMMAND="coder ssh" GIT_SSH_VARIANT=simple git push demo:lemonnetes main main:my-change
   ```

2. The agent's commits carry your Coder account's name and email. To change them, set the workspace's parameters, which restarts it: `coder restart demo --yes --always-prompt --parameter "git_name=Ana Example" --parameter git_email=ana@example.com`. Pass both values: without `--always-prompt`, Coder's CLI 2.40.0 keeps the last start's values, and with it, the CLI asks for any value left out.
3. Open Claude Code in the repository with `coder ssh -t demo -- 'cd lemonnetes && claude'`, and give it the task. It can't reach the issue tracker, so paste the issue's text, and ask for what you'd ask of a person, such as:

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

   Read its changes to `.github/` closely, since a workflow it adds or changes runs with the repository's secrets once pushed, or push to a fork first. Then push the branch and open the pull request as your own, in your own words, as [CONTRIBUTING.md](../../.github/CONTRIBUTING.md#ai-tools) asks.

## Add another agent

An agent is an image and the variables that point it at the gateway. Build its image as [deploy/coder/claude-code](../../deploy/coder/claude-code/Dockerfile) does, with uid 1000, home `/home/coder`, and the agent inside, since Coder's registry modules that install one at start need the internet. An agent that speaks OpenAI's API takes `/v1/chat/completions` or `/v1/responses` (Codex CLI, as of rust-v0.172.0, only the latter) at `https://lemonade.lemonade.svc:13308/v1`, with the key from the same Secret, and trusts `/etc/l8s/ca.crt` for the gateway only. Turn off its update checks, such as OpenClaw's `update.checkOnStart`, which the network blocks. Then either:

- **A template of its own:** copy [deploy/coder/template](../../deploy/coder/template) with the new image and variables, and push it under another name; each person picks one when they create a workspace.
- **One image with both:** add a `coder_app` for the new agent to the template, beside Claude Code's.

## Risks

- **Anthropic doesn't support it:** Claude Code's documentation says Anthropic [doesn't support routing Claude Code to non-Claude models through any gateway](https://code.claude.com/docs/en/llm-gateway), which this does. A new release may break it, so the image pins one, 2.1.334, until you change it.
- **Anthropic's terms set conditions** for running Claude Code in hosted sandboxes or other agent infrastructure, such as running the binary unmodified, as the Dockerfile does. Check that your use meets its [Legal and compliance](https://code.claude.com/docs/en/legal-and-compliance) page before you offer it.
- **Agents share the host's kernel,** so a kernel exploit could escape a workspace. They have no user namespace: the Terraform Kubernetes provider can't set `hostUsers: false` yet ([hashicorp/terraform-provider-kubernetes#2818](https://github.com/hashicorp/terraform-provider-kubernetes/issues/2818)).
- **The person's key is in the workspace's environment,** for the agent and anything it runs. Anyone who can read Secrets in `agents`, or create a pod or a Deployment there, can read every key, and so can Coder's owners, who can open any workspace unless `CODER_DISABLE_OWNER_WORKSPACE_ACCESS` is set. The template limits Coder's own workspace token, so it can't fetch the person's Git SSH key or tokens from Coder.
- **Claude Code's token counts read 0,** since Lemonade's Messages API reports no usage. Claude Code estimates its context itself, with `CLAUDE_CODE_MAX_CONTEXT_TOKENS`, and compacts on its own. The 0.6B test model returned an empty summary; on a Strix Halo's GPU, Qwen3.6-35B-A3B's summaries kept a planted code it recalled after compacting, and Qwen3-Coder-30B-A3B's didn't ([findings](../findings.md#on-a-strix-halos-gpu-qwen36-35b-a3b-and-gpt-oss-120b-each-passed-15-of-15-claude-code-tasks-and-recalled-a-planted-code-after-compaction)).
- **Some models worked outside the project:** on a Strix Halo's GPU, Qwen3-Coder-30B-A3B in 1 of 15 runs, and Qwen3-30B-A3B-Instruct-2507 in 5, used files under the home folder instead of the repository, then reported success; Qwen3.6-35B-A3B never did. In a workspace, the repository sits inside the home folder, which wasn't tested.
- **The home folder's size isn't enforced** on K3s's default storage, so an agent can fill the host's disk.

## Uninstall

`helm -n coder uninstall coder`, then `kubectl delete namespace coder agents`, removes Coder, its database, and every workspace, with their volumes, keys, and CA. The keys work at the gateway until you close them or delete their Users. End the port-forwards whose process IDs are in `.demo/port-forward.pid`, checking that each is still `kubectl`, since an ended one's ID may now be another program's. Then remove `.demo`. [Uninstall](lemonade-on-kubernetes.md#uninstall) removes Lemonnetes.

## Troubleshooting

**A workspace never connects.** `demo.sh` waits 5 minutes for the agent, then shows the pod; `kubectl -n agents describe pod` shows why:

- `CreateContainerConfigError`, with `secret "l8s-key-<id>" not found` among its events: the Coder user with that ID has no key yet. Issue one, as in [Give a person an agent](#give-a-person-an-agent).
- `ErrImagePull` or `ImagePullBackOff`: the image isn't on the node. Run the demo's script again with your distribution.
- `FailedScheduling`, with `Insufficient cpu` or `Insufficient memory`: the node has no room left. `kubectl describe node` shows what its pods request.

**`demo.sh` stops.** The lines before say which step failed. Fix it, and run the script again.

**Claude Code says "SSL certificate verification failed".** The `l8s-ca` ConfigMap is missing or old. Copy the certificate into it again, as `demo.sh` does, and restart the workspace.

**Claude Code says "Not logged in · Please run /login".** The gateway refused the key with a 401: it was closed or expired, or its User was deleted. Claude Code retries for about three minutes first. Issue a new key into the person's Secret, as in [Give a person an agent](#give-a-person-an-agent), and restart their workspace.

**Claude Code says "Failed to authenticate. API Error: 403 no_deployment_for_label: this key may not use that model".** No engine serves the template's model for exactly the key's tags: add one, or issue a key with an engine's tags.

**Claude Code reports another API error.** The gateway refused the request; [Troubleshooting](troubleshooting.md#errors-from-the-gateway) explains the error's code.
