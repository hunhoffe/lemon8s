# Proposal: GPU memory as a resource, and the eviction ladder

Status: on the roadmap, as [GPU memory that Kubernetes counts](../../ROADMAP.md#gpu-memory-that-kubernetes-counts) and [the eviction ladder](../../ROADMAP.md#the-eviction-ladder); not built.

## The problem

Kubernetes doesn't count GPU memory. A discrete GPU's VRAM is outside the host's memory altogether. On a Strix Halo, the GPU's working memory is system memory that the GPU maps, called GTT, capped at 62.5 GiB by default, and neither the pod's memory accounting (its cgroup) nor the kubelet sees it. So in the first release ([design.md](../design.md#engines-sized-under-the-gpus-memory-planned)):

- **Kubernetes can't refuse an engine that doesn't fit.** The operator sizes engines by hand, from a table.
- **On a Strix Halo, an engine past the cap still loads, and spills.** Lemonade and llama.cpp give no warning, and the engine runs from host memory, slower.
- **Under memory pressure, nothing steps in gently.** The kernel's OOM killer and the kubelet act alone, and an OOM kill in the Lemonade pod ends every engine on the host.

## A ledger for GPU memory

Kubernetes counts GPU memory as an extended resource, one ledger beside CPU and host memory.

- **The resource.** Each Node advertises `l8s.io/gtt-mib`: the larger of its GTT and VRAM, less 2 GiB, from amdgpu's sysfs files, or a cap the operator sets. On a discrete GPU it's the VRAM. Engine pods request their engine's size, and Lemonade requests none, so nothing counts twice. GPU memory isn't also requested as pod memory, for the same reason.
- **The writer.** A drop-in on the K3s agent's service (`ExecStartPost=`, an estimated 20 lines of shell) writes the value to the Node's status with the kubelet's own credential on every start, since the kubelet zeroes extended resources when its device-manager checkpoint is gone. The Node authorizer allows that write but not a read of `nodes/status`, so the drop-in sends a plain PATCH, since `kubectl patch --subresource=status` reads first. Once hosts join through Node Feature Discovery ([several hosts](several-hosts.md#conformance)), a feature file and a NodeFeatureRule take over.
- **Each engine's size** is its weights, plus its `ctx_size` times its KV bytes per token, plus overhead, computed by the chart or given in values. The `ctx_size` already covers every slot: the chart sets it to the context for one request times the engine's parallelism. The render fails when an engine exceeds every host's budget, and the scheduler refuses the rest per host, visibly: "Insufficient l8s.io/gtt-mib".
- **Outside the ledger** stay the owner's apps, the K3s server, and Lemonade's host memory for each engine.
- **A spill becomes a failure you can see.** On engine hosts whose GPU maps system memory, such as a Strix Halo, the kernel's GTT limit (`ttm.pages_limit`) and the kubelet's `system-reserved` sit at the same budget, so an engine that outgrows it is killed in its own pod instead of slowing down silently.
- **When the kernel's limit changes,** the next start writes the new value. Running pods stay, since extended resources are checked only at admission, and the next admission fails visibly.

Later, per-engine GPU memory from `fdinfo` gives metrics, and Kubernetes' Dynamic Resource Allocation with consumable capacity, or the amdgpu driver's own accounting, once it exists, replaces the extended resource. Charging GTT to the memory cgroup in the driver isn't merged upstream; [issue 9233](https://github.com/ROCm/TheRock/issues/9233) in TheRock, ROCm's build project, closed with ROCm's udmabuf path instead, which Vulkan engines don't use.

Checked instead:

- **Lemonade's own accounting.** Lemonade never refuses a load over its context estimate, and its `auto_evict` gives no lead time and would act beside KEDA.
- **A DRA driver today.** HAMi's amd-dra-driver hooks HIP allocations, which Vulkan engines bypass, and its limit covers VRAM, not GTT. dra-driver-dri only accounts, and AMD's own DRA driver gives pods sharing a GPU no memory limit each.

## The eviction ladder

When memory runs short, the gentlest step that helps comes first, and nothing is ever killed in bulk:

| Step | What happens | Who acts |
| --- | --- | --- |
| 0. Prevent | Quotas per person, the GPU-memory budget, the agents' budget per host, and fixed `ctx_size` | Kubernetes and the chart |
| 1. Reclaim | Idle agent VMs give memory back, by balloon or virtio-mem; nobody stops | The driver, through each agent's supervisor |
| 2. Scale idle engines down sooner | The cooldown of KEDA, Kubernetes' event-driven autoscaler, shortens for idle engines | The driver, through KEDA |
| 3. Stop idle runs early | Least recently active first, the largest first among equals, with a grace period to save files | The driver, through each agent's supervisor |
| 4. Soft eviction | The kubelet evicts one pod at a time, with a grace period | The kubelet |
| 5. Hard eviction or OOM | Agents before engines, by QoS class | The kubelet and the kernel |

The driver for steps 1 to 4, an estimated 300 lines, lives in the [agent controller](firecracker-agents.md#the-agent-controller), which holds the rights to resize and stop agents; the gateway holds none. It watches a pressure signal, each Session's last activity, each agent's CPU, Nodes, and Sessions, and acts through existing levers. Starting runs needs no admission code of its own: with `system-reserved` at the GPU-memory budget, the scheduler sees honest allocatable memory and places runs itself. `system-reserved` lowers what pods may be given, not the kubelet's `memory.available`, which soft eviction reads: on a Strix Halo, two Lemonade pods filling 62 GiB of GTT moved it by −619 MiB, then +247 MiB. On a discrete GPU, whose VRAM isn't host memory, `system-reserved` stays at the host's own needs.

To shrink a VM, the guest shrinks first, then the pod; to grow, the pod first, then the guest, preferring virtio-mem. A pod's limit never goes below what its guest holds: the kubelet skips a memory limit decrease below current use, by its docs as a best effort with no guarantee, and in a test it skipped the shrink and showed the error 15 s after the patch. Step 4's settings (`evictionSoft`, `evictionSoftGracePeriod`, and `evictionMaxPodGracePeriod`) wait for a measurement of the warning signal.

Step 1 is best effort: a compromised guest can ignore the balloon, so step 0's budgets assume every VM uses all its memory. Step 1 balloons without lowering the pod's requests, which would let the scheduler promise the memory to a new pod. Free page reporting, where the guest hands freed pages back on its own, may do step 1's work with no driver code.

Kueue, the descheduler, the Vertical Pod Autoscaler, and systemd-oomd were checked as the driver; none sees GTT or reclaims before it kills.

## Tests

- An engine that doesn't fit stays Pending with "Insufficient l8s.io/gtt-mib".
- The node's writer sets the resource with the kubelet's credential, and again after the kubelet restarts.
- Injected pressure balloons an idle VM first, then stops the least recently active idle run, and touches no engine.

## The evidence

On a Strix Halo (Ryzen AI Max+ 395, 128 GB), with Vulkan:

- **GTT is invisible to Kubernetes.** Loading Qwen3-4B Q4_K_M at Lemonade's default context, 262,144 tokens, took 40,155 MiB of GTT and 40,482 MiB from the host's available memory, while the pod's `memory.current` rose 158 MiB and the kubelet's `memory.available` fell 86 MiB (one snapshot).
- **A spill is silent.** Past the 62.5 GiB cap, a third engine loaded with no warning, put 21,691 MiB in GTT and 20,091 MiB in ordinary process memory, and decoded at 36.9 tok/s, against 67.0 for an engine inside GTT (n = 1 each; the engines also differ in context, 262,144 against 131,072 tokens).
- **The KV cache dominates at agent lengths.** Qwen3-4B's f16 KV cache takes 144 KiB per token, so one 68,000-token conversation takes 9,562.5 MiB (derived from the model's configuration). As a check, 262,144 tokens at 144 KiB plus the 2,382 MiB file comes to 39,246 of the 40,155 MiB measured.
- **The ladder's mechanisms work, one agent at a time,** with Firecracker in a K3s pod: the balloon returned 448 MiB to the host in 67.8 ms (n = 10, free page reporting off); growing a guest by 1 GiB took 112 ms with virtio-mem and 180 ms with the balloon, and shrinking it 239 and 238 ms (n = 10).
- **Free page reporting returns memory with no host action.** Of 512 MiB freed in the guest, it returned 458 MiB within 10 s on Firecracker.
- **No signal warns yet.** With swap off, ramps of synthetic agents ended in OOM kills, not stalls: memory pressure (PSI `some`) stayed at or below 1.08% at the last step before the kills.

The steps together aren't measured.

## Open questions

- Which signal warns before an OOM kill: PSI, `memory.events` `high` counts, available memory less the GPU-memory reserve, or power and clocks. With swap off, PSI didn't warn.
- Whether `ttm.pages_limit` at the budget turns a spill into an OOM kill in the engine's pod, as intended.
- How fast Node Feature Discovery restores a value the kubelet zeroed.
- Steps 1 and 3 need [agents in microVMs](firecracker-agents.md), and step 2 needs [engine pods](engine-pods.md).

## What brings it in

- **The ledger:** a second GPU host joining, an engine that Kubernetes places, or a spill seen on one host.
- **The ladder:** the first OOM-killed or evicted pod, plus a signal that warns before it.
