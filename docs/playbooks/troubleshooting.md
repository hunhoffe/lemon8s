# Troubleshooting and questions

## Errors from the gateway

**An app gets an error from the gateway.** Its `error.code` says why; on `/v1/messages`, the error is in Anthropic's shape, and its `error.message` starts with the code. A code that isn't below is Lemonade's own, passed on as it came, such as `model_load_error`:

| Status | Codes | What to do |
| --- | --- | --- |
| 401 | `invalid_api_key` | Send the key as `Authorization: Bearer <key>` or `x-api-key: <key>`. A missing, closed, or expired key, or one whose User was deleted, gets only this; the gateway's log has the reason. Issue a new key |
| 403 | `no_deployment_for_label`, `label_exceeds_clearance` | No engine serves that model for the key's exact tags, or the key's tags now exceed the User's clearance; add an engine, or issue a key with the right tags |
| 403 | `unknown_deployment`, `deployment_serves_other_label`, `deployment_serves_other_model`, `request_cut` | The engine was deleted, replaced, or given other tags before or while the request ran, as an upgrade that changes `engines` does; an answer that isn't streamed is then withheld. Send the request again |
| 400 | `operator_field`, `stored_state`, `unsupported_input`, `missing_model`, `invalid_model`, `invalid_json`, `invalid_body`, `duplicate_field`, `too_many_fields` | Fix the field the message names; a body has each field once, and at most 128 |
| 400 | `field_not_served`, `invalid_form` | On `/v1/embeddings`, `/v1/rerank`, `/v1/audio/transcriptions`, `/v1/audio/speech`, and `/v1/images/generations`, send only the fields the message lists for the route. Send speech to text as a `multipart/form-data` form with the audio uploaded as its `file` |
| 400 | `field_out_of_range` | Ask for one image a request, of a size the message lists, in 1 to 50 steps, or send at most 4,096 characters to speak at once, at a speed from 0.25 to 4, each field as the number or text it is |
| 400 | `prompt_control` | Take `sd_cpp_extra_args` out of the image's prompt: it would set stable-diffusion.cpp's settings past the gateway's bounds |
| 400 | `system_role` | On `/v1/messages`, put system text in the top-level `system` field, not in a `messages` entry; Claude Code does this itself when it retries |
| 404 | `route_not_served` | The gateway doesn't serve that path; the message lists the paths it does |
| 405 | `method_not_allowed` | Send `/v1/models` as GET, `/mcp` as POST or DELETE, and the other paths as POST |
| 408, 413 | `body_timeout`, `body_too_large` | Send the body within 30 seconds, and under 16 MiB |
| 429 | `engine_busy` | The engine has `engineParallel` requests running and 32 waiting, or one waited 30 seconds; retry after the `Retry-After` seconds |
| 503 | `gateway_busy` | The gateway is reading 128 MiB of request bodies at once; retry shortly |
| 502 | `engine_unreachable`, `engine_timeout`, `engine_answer_truncated` | Lemonade stopped or hung; `l8s logs` shows why. `engine_answer_truncated` also means an answer that isn't streamed passed 8 MiB, such as long speech as `wav`; ask for `mp3`, or less at once |
| 502 | `engine_misconfigured` | Lemonade refused the gateway's key or didn't know the engine: restart the gateway after replacing Lemonade's keys, and check `l8s logs gateway` |
| 503 | `deployment_not_ready`, `node_not_ready`, `not_ready`, `unavailable` | The engine or the gateway is starting or stopped; `l8s status` shows each engine's readiness, and why not |
| 200 on `/mcp` | `unknown_tool`, `tool_serves_other_label`, `internet_tool_public_only` | A refused tool call comes back as a JSON-RPC error whose message starts with the code: the Tool doesn't exist or control refuses it, it isn't approved for one of the key's tags, or it reaches the internet and the key has tags. `kubectl -n lemonade get tools` shows each Tool's tags |
| 400 on `/mcp` | `batch_not_served`, `method_not_served`, `invalid_message` | Send one JSON-RPC message per request, of the methods the message lists |
| 404, 503 on `/mcp` | `tools_not_enabled`, `no_tools` | Turn tools on, as [Give keys shared tools](shared-tools.md) shows; or no Tool is served yet, which `kubectl -n lemonade get tools` shows |
| 429 on `/mcp` | `too_many_tool_calls` | The key has 2 tool calls running; retry after the `Retry-After` seconds |
| 403, 404 on `/mcp` | `session_of_another_key`, `session_not_found` | An MCP session belongs to the key that began it, and the gateway forgets one after 30 minutes unused or a restart; begin a new session |
| 502 on `/mcp` | `tools_unreachable`, `tools_timeout` | agentgateway didn't answer; `kubectl -n lemonade logs deploy/lemonade-agentgateway` shows why |
| 500 | `unknown_request`, `request_not_unstarted`, `request_not_started` | The gateway lost track of the request, which is a bug: retry, then report it with `l8s logs gateway` |

## Problems and fixes

**Apps fail with an expired certificate.** The chart's own certificate lasts 825 days, and only an install or upgrade from its day 795 on replaces it; a rollback reapplies the old one. Check its dates as step 3 of [Give each person a key](lemonade-on-kubernetes.md#give-each-person-a-key) shows, upgrade with `helm -n lemonade upgrade lemonade deploy/chart/lemonnetes --reset-then-reuse-values`, and give apps the new certificate, as its step 6 does.

**The pod stays Pending.** `l8s status` shows why. `Insufficient amd.com/gpu` means no device plugin offers the GPU: check that it runs, with `kubectl -n kube-system get pods`, and that the node offers it, with `kubectl get node -o jsonpath='{.items[0].status.allocatable}'`.

**An install, upgrade, or rollback fails on a hook, and Lemonade stays stopped.** `l8s logs download` says why: a declared model didn't import, its files didn't download or differ from their pins, or an engine build didn't install. A model whose checkpoint, source, or recipe changed under the same name doesn't import, and neither does one whose recipe needs a device the Job doesn't have, such as `flm` without an NPU. The Job tries a failure other than a pin twice more, and Helm waits for it up to its `--timeout`, 5 minutes by default. Fix the values and upgrade again, or return to the revision before with `helm -n lemonade rollback lemonade`, which downloads its models and starts Lemonade; [Declare models](models.md#declare-models) says what to do for each failure. A failed `lemonade-stop` Job's log says why Lemonade didn't stop.

**Lemonade says it's in offline mode.** It serves only declared models, and refuses `lemonade pull`. Declare the model, as [Declare models](models.md#declare-models) shows.

**`helm install --wait` fails with "PVC is not Bound".** Install without `--wait`, `--rollback-on-failure`, or `--atomic`: on storage that binds a volume once a pod first uses it, as K3s's and kind's default storage does, that pod is the download Job, which Helm starts only after it stops waiting, so finish with `helm -n lemonade upgrade lemonade deploy/chart/lemonnetes --reset-then-reuse-values`.

**`helm install` stops with "Set deviceGroups".** The pod needs the host groups that may open the GPU's device files. Pass `--set "deviceGroups={$(getent group render | cut -d: -f3)}"`.

**`helm install` or `helm upgrade` stops with "chart requires kubeVersion".** Lemonnetes needs Kubernetes 1.35 or newer, and `kubectl version` shows what the cluster runs. Upgrade the cluster first. For K3s, run its install script again with a newer `INSTALL_K3S_VERSION`, as [Run it on several hosts](several-hosts.md#set-up-the-hosts) step 3 does, one minor version at a time.

**The download Job fails with "Couldn't resolve host name".** Pods can't resolve names, even if the host can. Check with `kubectl run dns-check --rm -i --restart=Never --image=busybox:1.37 -- nslookup huggingface.co`. On networks where some of the host's DNS servers don't answer, point K3s at one that does (`resolvectl status` shows which one the host uses):

```bash
echo "nameserver <a DNS server that answers>" | sudo tee /etc/rancher/k3s/resolv.conf
echo "resolv-conf: /etc/rancher/k3s/resolv.conf" | sudo tee -a /etc/rancher/k3s/config.yaml
sudo systemctl restart k3s
kubectl -n kube-system rollout restart deploy/coredns
```

**The port-forward fails.** Another program on the host holds port 13308. Forward another local port, such as `l8s forward --port 13309`, and use it in the URL.

**Apps get "connection refused" after an upgrade or restart, without the gateway.** The port-forward ended with the old pod. Start it again; `l8s forward` follows the gateway's pod instead.

**A small model takes most of the GPU's memory.** Lemonade sizes the context automatically. On a Strix Halo, Qwen3-4B-Instruct-2507 got a 262,144-token context and took about 39 GiB; with `--ctx-size 8192` it took under 4 GiB. Give the model a context in values, such as an engine's `ctxSize`, or `settings.ctx_size=8192` for every model, in an upgrade. To try a size before you set it:

```bash
l8s models load Qwen3-4B-Instruct-2507 --ctx-size 8192
```

**The pod restarts when it loads a model.** If `l8s status` shows `last ended OOMKilled`, Lemonade picked a context that doesn't fit. It sizes the context from the host's memory, which ignores the pod's memory limit, and the limit of a node that runs in a container, such as minikube's. Set a context small enough to fit, such as `--set settings.ctx_size=8192`, in an upgrade.

**A model runs on the CPU, though the host has a GPU.** With `backend=auto`, Lemonade picks the best llama.cpp build already on the volume, and the download Job installs one only when there's none. So once only the CPU build is there, `auto` keeps using it. Set the backend you want, and give the pod the GPU again if you ran it on the CPU only: `--set backend=vulkan --set "devices.amd\.com/gpu=1"`, in an upgrade.

**After a reboot, a Lemonade pod shows `UnexpectedAdmissionError`.** The kubelet admitted it before AMD's device plugin offered the GPU again. The Deployment replaces it with a pod that runs; `kubectl -n lemonade delete pod --field-selector=status.phase=Failed` removes the failed one.

**The GPU's memory stays taken after `sudo systemctl stop k3s`.** Stopping K3s leaves its pods running, Lemonade's engines included. `sudo /usr/local/bin/k3s-killall.sh` stops them, and keeps the cluster's data.

**`kubectl` says K3s's certificate has expired.** K3s's certificates last a year, and K3s renews them only when it starts within 120 days of their end. `sudo systemctl restart k3s` renews them, so restart K3s at least once in that window each year.

**The host's disk fills up.** On K3s, the volume lives on the host's disk, under `/var/lib/rancher/k3s/storage` by default, and its size isn't enforced. Remove models you don't need from `models` and upgrade, or install K3s with `--default-local-storage-path` pointing at a larger disk.

## Questions

**How safe is it?** Without the gateway, only its host can reach it, every request but Lemonade's liveness check needs the API key, and that key can't change Lemonade's settings, though with the Lemonade release the chart pins, it can still load and delete models, read Lemonade's log, its slots, and the latest request's token counts, and erase slots. Lemonade runs offline, and its pod reaches nothing: only the download Job reaches the internet, and, if you list hosts for it, the docs fetcher's proxy, only to those hosts. The pod runs without root, privileges, or a writable root filesystem. There's no TLS, everyone shares one key, and until llama.cpp's fix for [issue 27148](https://github.com/ggml-org/llama.cpp/issues/27148) ships in a Lemonade release, its cache can carry one conversation's content into another. With the gateway, [security.md](../security.md) states what Lemonnetes protects, and what it doesn't.

**Does it run on Windows?** Yes, on the CPU, in Rancher Desktop, as the README's [Try it](../../README.md#try-it) shows.

**Does it work with other GPUs, or with NPUs?** The chart requests any device a device plugin offers, through `devices`, but only AMD's GPU device plugin on a Strix Halo has been tested. NPUs are planned.

**Why Kubernetes instead of Lemonade on its own?** Without the gateway, Lemonnetes gives apps on one host, and on other computers through SSH, one Lemonade server with an API key, managed by Kubernetes. For one person on one host, Lemonade on its own does that with fewer steps. With the gateway, it adds HTTPS, a key per person, an engine per set of data tags, and several hosts behind one URL.
