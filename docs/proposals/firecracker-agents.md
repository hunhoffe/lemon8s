# Proposal: agents in Firecracker microVMs

Status: on the [roadmap](../../ROADMAP.md#agents-in-firecracker-microvms), not built.

## The problem

In the first release, a hosted agent runs in a hardened container ([design.md](../design.md#the-hardened-workspace-pod-on-main)). Two risks remain:

- **The agent shares the host's kernel.** A container escape reaches the host, its Secrets, the cluster's database, and the gateway's CA.
- **The key sits in the agent's container.** A steered agent can read it and use it until it expires, though it can only reach the gateway, Coder, and DNS.

A [key-holding sidecar](../../ROADMAP.md#a-key-holding-sidecar), also on the roadmap, takes the key out of the agent's container without a VM. This proposal does both: it puts each agent in its own microVM, with no network device and no key inside.

Most agent frameworks trust the agent's loop and sandbox only its tools. Lemonnetes can't, since the loop reads untrusted data, so the whole agent runs in the VM, and a proxy outside it adds the credential.

## The design

```mermaid
flowchart LR
  subgraph pod["Agent pod, one per run"]
    subgraph vmm["vmm container: /dev/kvm, no Secret"]
      sup["Supervisor"]
      subgraph vm["Firecracker microVM: no network device, no key"]
        agent["The agent"]
        socat["socat: the gateway's port over vsock"]
      end
    end
    relay["relay container: the key, no /dev/kvm"]
  end
  agent --> socat
  socat -->|"vsock, through a shared socket directory"| relay
  relay -->|"HTTPS, adds the key"| gateway["Gateway"]
```

### The pod: a relay and a VMM

One agent runs per Firecracker microVM, and one microVM per pod. The pod has two containers, with separate uids, sharing only the directory that holds the VM's vsock socket:

- **`relay`** mounts the Secret with the agent's key and has no `/dev/kvm`. It listens on the socket and forwards each request to the gateway over TLS, adding the key.
- **`vmm`** runs Firecracker and the supervisor. It has `/dev/kvm` and no Secret.

A VMM escape then holds no key, and can't reach the relay's memory. The pod runs with `hostUsers: false`, and nobody gets `pods/exec`, `pods/attach`, or `pods/portforward` on agent pods, since exec reaches the VMM's API socket. The pod reaches only the gateway's port: `dnsPolicy: None` with an unreachable nameserver, and `hostAliases` for the gateway.

The pod is the jail. Firecracker's jailer needs root, SYS_ADMIN, and syscalls the default seccomp profile blocks, so it would need a privileged pod. Firecracker runs without it, under the pod's uid, cgroup, and network namespace.

Firecracker delivers a guest's vsock connection to a Unix socket on the host, so an off-the-shelf proxy fits as the relay. Three are candidates: a small Rust relay on hyper (estimated at 150 lines), nginx, and Envoy's credential injector. One runs in every agent pod, so the choice rests on per-pod memory alone, measured at 10 and 50 pods; Envoy idled at 16.4 MiB. The relay's access log, in the shared directory, tells the supervisor when gateway calls happen.

### Inside the VM

The guest has no network device. Inside it, socat (`TCP-LISTEN:<port>,fork VSOCK-CONNECT:2:<port>`) forwards the gateway's port over vsock to the relay. The agent sees an ordinary base URL and a placeholder key. Any OCI image whose entrypoint runs an agent works: its workspace is at `/workspace`, and it gets `OPENAI_BASE_URL` and `OPENAI_API_KEY`, or the variables its framework reads, such as Claude Code's or Goose's Lemonade provider's.

### The supervisor and the run's bounds

The supervisor, estimated at 250 lines, cold-boots the VM with transparent huge pages, the root filesystem and workspace drives, a vsock device, and a balloon device for the eviction ladder. A run has two bounds:

- **At most 8 hours.** Each run is a Job with `activeDeadlineSeconds: 28800`, `backoffLimit: 0`, and `podReplacementPolicy: Failed`, and one Job name per agent, so one agent runs once at a time.
- **An idle stop after 15 minutes.** A run is idle when no gateway call is in flight or finished within the window, and the `vmm` container's CPU stays under 5% of one vCPU for a minute. The 5% is a starting value, to be checked against a busy build that makes no model calls. The supervisor reads the CPU from its own cgroup's `cpu.stat`, which needs no credential and works while the API server is down.

Both bounds are AWS Bedrock AgentCore Runtime's defaults for a session's microVM (`maxLifetime` of 28,800 s and `idleRuntimeSessionTimeout` of 900 s), and published sessions outlast them: in FreeInference's trace, 10% of human-driven coding-agent sessions ran past 8.1 hours, and on one day of GitHub Copilot's coding-agent data, 10% of the gaps between turns exceeded 1,917 s (our computation; [findings](../findings.md#7-what-do-real-chat-and-agent-workloads-look-like)).

On a stop or a SIGTERM, the supervisor asks the guest to stop the agent, waits up to the pod's 30-second grace period for the workspace to flush and unmount, ends the VM, and exits. The run's memory is gone; the next run starts fresh from the image plus the workspace's files. Cold boots mean no templates, no snapshots, and no reseeding of cloned guests. Snapshots come back only if agent frameworks turn out not to resume from their files.

Resources: the pod is Burstable, with a CPU request of 50m, a CPU limit equal to the VM's vCPUs, and a memory request equal to its limit. The VM runs in a child cgroup with a `memory.max` below the container's, so an OOM kill takes the VM and leaves the supervisor to flush the workspace and report.

### The root filesystem, built from the agent's image

An unprivileged Job with no network streams the agent's OCI image into an ext4 file system: `crane export` through a filter into `mke2fs -t ext4 -d -` (e2fsprogs 1.47.1 or newer), estimated at 50 lines of shell. The filter clears setuid and setgid bits, logging each, and fails the Job on a device or fifo entry. Refusing setuid files outright would reject plain base images: `debian:trixie` carries 12 setuid and setgid entries and no device nodes. The filter sits in front of mke2fs, so a refused entry truncates the stream and mke2fs fails. debugfs then adds the guest's init without mounting anything. There's no unpack step, since an unprivileged unpack can't keep root ownership.

### `/dev/kvm` for the pod

A device plugin built from source hands out `/dev/kvm`. If squat/generic-device-plugin passes the test of two engines sharing the GPU from separate pods ([engine pods](engine-pods.md)), it hands out `/dev/kvm` too, so there's one plugin to build, scan, and attest. If it doesn't, analogsea's kvm-device-plugin v0.2.0 does. Lemonnetes builds either one from source, so it can scan and attest the image itself. containerd's `device_ownership_from_security_context` keeps the pod non-root.

No other route gives a restricted pod `/dev/kvm`: cgroup v2 blocks a hostPath device, CDI by pod annotation never delivered it on kind or K3s, NRI's device injector grants any device an annotation names, and no DRA driver exists for KVM.

### The host

Firecracker supports host kernels 5.10, 6.1, and 6.18, tested on AWS servers only, so Lemonnetes runs its own tests on every kernel or Firecracker bump. Since Linux 6.19, on a CPU without an invariant TSC, KVM can storm vCPUs with interrupts (guest steal time of 3–24% on Firecracker hosts, still present in 7.0.3), so an agent host needs `constant_tsc` and `nonstop_tsc` in `/proc/cpuinfo`.

Firecracker's releases are unsigned, so Lemonnetes pins Firecracker 1.18 by SHA-256 and checks it in CI, and never runs a version that [advisory GHSA-48ww-rqpp-2mgm](https://github.com/firecracker-microvm/firecracker/security/advisories/GHSA-48ww-rqpp-2mgm) affects, 1.16.1 or earlier.

### The agent controller

Control's library runs in its own Deployment, with its own ServiceAccount holding every right over agents' lifecycle, and the gateway holds none of them. It:

- creates agent-band keys for the person who asked, through an object that person creates under their own Kubernetes identity; an admission policy checks that each key is agent-band, owned by the person who asked, and within their clearance;
- creates a namespace per person on their first agent, `l8s-agents-<person>`, with a ResourceQuota, a LimitRange, default-deny NetworkPolicy, and restricted Pod Security, and deletes it with the person's User, since a later User of the same name would otherwise inherit it;
- stops a revoked person's runs: when a key or its person is revoked, or the key expires, it deletes the run's pod, and the VM ends within the pod's 30-second grace period after that;
- resizes agent pods in place, and runs the [eviction ladder](gpu-memory-ledger.md#the-eviction-ladder)'s steps 1 to 4. ResourceQuota re-checks each resize, so per-person caps hold without code.

A compromised gateway faces the LAN, so it shouldn't be able to mint keys or stop and resize agents. Self-service needs a Kubernetes identity for each person, through OIDC in the API server's settings; without it, an operator creates the request on the person's behalf.

### Placement

Agent pods run only on always-on hosts, never on a workstation, and beside engines of their own [trust group](several-hosts.md#labels-only-an-admin-can-set) only. With two or more always-on hosts, they stay off the host that runs the control plane, which holds the cluster's database, the CA, and every Secret. On a one-host install they run there, and [security.md](../security.md) states the exposure.

For density, K3s's 110 pods per node rises with `kubelet-arg: ["max-pods=300"]`, and the pod range with `kube-controller-manager-arg: ["node-cidr-mask-size=22"]`, which a node takes only when it joins.

### Checked instead

- **A node daemon that runs every VM,** or Virtual Kubelet with a provider that boots VMs: the VMs' memory escapes ResourceQuota and the kubelet's cap on pods, and the daemon is a privileged target outside RBAC.
- **Kata Containers 4.4.0, kata-fc included:** every VM gets a tap device, so the guest would hold the key, and each pod costs 130 MiB and 0.25 CPU of overhead.
- **Agent Substrate v1.0.1:** root workers with SYS_ADMIN and NET_ADMIN, a tap device per agent, and PostgreSQL and an object store to run.
- **OpenShell v0.1.10,** the closest open design, a libkrun microVM with no network device: it would be a second control plane, enforcing by network policy rather than labels.
- **gVisor:** a weaker boundary than a VM.

Cloud Hypervisor is the fallback VMM.

## Tests

- An agent reaches its exact-label engine, and egress to the internet, another pod, and CoreDNS fails.
- The `vmm` container can't read the Secret, and the key is absent from the guest.
- Deleting the Session or the User cuts the run's streams.
- The idle stop, the deadline, and eviction lose the run's memory, and the next run keeps the workspace's files.
- A CPU-busy agent that makes no gateway calls isn't stopped at 15 minutes.
- Goose's Lemonade provider completes a chat from inside the VM.

CI runs them on kind, on GitHub's hosted x64 runners, which give `/dev/kvm` after a udev rule.

## The evidence

Measured on a Strix Halo (Ryzen AI Max+ 395, 128 GB), with Firecracker 1.18 and a Linux 6.18.66 guest:

- **Memory:** an awake synthetic agent (1 vCPU, a 1 GiB guest, 300 MiB of unique data touched, 5 ms of work every 10 s) cost 370.0–371.3 MiB of host memory, at 100 agents and at the largest counts that fit. Pausing agents freed none of it.
- **Density:** keeping 16 GiB of memory available, 272 awake agents fit with no model and 176 beside Qwen3-4B at 262,144 tokens (about 40 GiB of GTT), on Firecracker and on Cloud Hypervisor (one ramp each, in steps of 16); the next step ended in OOM kills, not stalls.
- **Inference beside idle agents:** with 0 to 176 agents awake beside Qwen3-4B Q4_K_M, time to first token stayed at 978–1,017 ms and decode at 67.2–68.1 tok/s (n = 10 each; the 0-agent baseline ran 6 hours earlier, so differences under 3% aren't resolved).
- **Boot:** for a guest that touches 300 MiB before it reports ready, transparent huge pages brought a cold boot from 1,207 ms to 199 ms.
- **In a pod:** in a privileged K3s pod without Firecracker's jailer, the 15 Firecracker medians rerun there were within −12.5% to +1.0% of the same runs on the host. The Cloud Hypervisor, free page reporting, and inference runs weren't rerun in a pod. Host and pod ran in sessions 4 hours apart, so session and pod effects aren't separated.
- **Resizing:** growing a guest by 1 GiB took 112 ms with virtio-mem and 180 ms with the balloon, and shrinking it 239 and 238 ms (n = 10), pod resize included.
- **The root filesystem:** an image streamed through the filter into ext4 booted in Firecracker 3 of 3 times, with `docker export` in place of `crane export`. Unprivileged, with no network, mke2fs built `debian:trixie` in 0.26 and 0.32 s, and a planted device node failed the build.
- **The host kernel:** on Linux 7.0 with an invariant TSC, boot, vsock, the balloon, and virtio-mem worked, with no kernel warnings.
- **`/dev/kvm` in a restricted pod:** reached on kind, as a functional check only.

Published for comparison: agent sandboxes held a median of 396–635 MB per container at the end of a task (Can et al., arXiv 2611.35212).

No real agent framework has run in one of these VMs yet.

## Open questions

- **How a person reaches a microVM agent.** The first release reaches agents through Coder, whose workspace agent connects out to Coder's control plane. A guest with no network device can't, so microVM agents either run as unattended runs started from the CLI, with no browser terminal, or carry Coder's connection over vsock the way the relay carries the gateway's. Neither is designed yet.
- Whether `hostUsers: false` works with `/dev/kvm` on a real node: every run in a pod so far was privileged.
- Whether an agent framework resumes a task from its files after a cold start, and how long a start through a pod takes.
- How the filter handles hostile entries (links, path traversal, and huge files), and whether `crane export` matches `docker export`.
- How an agent's key is renewed, and who may start a run.
- SMT off, as Firecracker recommends between tenants, or core scheduling per VMM.
- Several agents in one run: workers in one VM share one key and one audit identity, and VMs with no network device have no channel between them.
- Whether GitHub's hosted runners run nested Firecracker reliably enough for CI.
- Windows: WSL2's nested virtualization broke on AMD after Windows update KB5127648 ([microsoft/WSL issue 41947](https://github.com/microsoft/WSL/issues/41947)), so this needs Linux with KVM.

## What brings it in

Either:

- a team's review that requires no network device in the agent's VM;
- a published container escape for the pinned kernel and container runtime.
