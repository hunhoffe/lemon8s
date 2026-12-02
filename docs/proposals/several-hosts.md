# Proposal: several hosts

Status: on the [roadmap](../../ROADMAP.md#several-hosts), not built.

## The problem

The first release runs on one host ([design.md](../design.md#the-host-and-the-cluster)). That host is a single point of failure, and its GPU's memory caps the team: a Strix Halo's 62.5 GiB of GTT, for example, fits three Qwen3-30B-A3B engines, each taking 4 requests of 8,192 tokens: on the prototype, one such engine took 19.4 GiB of GTT (in Docker, one run). A team that grows brings more hosts, of whatever kinds it has: servers nobody uses day to day, and workstations whose owners do.

Several hosts raise questions one host doesn't:

- Which hosts may serve which tags? A workstation's owner is root on it, and could read what it serves.
- How does a host join and leave without an operator editing values on every change?
- How does a host get its models without each host downloading every model?

## The design

Several hosts form one Kubernetes cluster behind one gateway. Each host joins and leaves with one command, run on the host, and the cluster reacts on its own, with no `helm upgrade`.

### Labels only an admin can set

Kubernetes' NodeRestriction admission stops a node from setting labels under `node-restriction.kubernetes.io/` on itself, so only an admin can. Lemonnetes keeps its placement facts there:

| Label | Meaning |
| --- | --- |
| `node-restriction.kubernetes.io/l8s-admitted` | The host is admitted |
| `node-restriction.kubernetes.io/l8s-tag-<tag>` | The host may serve `<tag>`; an engine needs every tag of its label |
| `node-restriction.kubernetes.io/l8s-trust-group` | The host's trust group, the set of hosts that may serve the same tags |
| `node-restriction.kubernetes.io/l8s-owner` | The workstation's owner, a User |
| `node-restriction.kubernetes.io/l8s-always-on` | A server: may run agents, and may serve tagged work with no owner |

ModelDeployments place engines with a `nodeSelector` over these labels only; a rule on the CRD requires every key to start with `node-restriction.kubernetes.io/`.

### The owner's clearance

Each workstation has an owner label naming a User. An admission policy, with Users as its parameters, refuses a tag label the owner isn't cleared for, and control checks again at every decision. A host with no owner serves only public work, unless it's an always-on server.

The policy checks a Node only when its tag or owner labels change, since checking every update would refuse a cordon or any other change once the owner's clearance narrows. An owner label that names no User is cleared for nothing.

Engines with no tags need no tag label, so they'd land on hosts trusted for tags and share that trust group's Lemonade and key. A host trusted for tags therefore carries a taint that only its trust group's engines tolerate.

The first release's [CPU weight for the owner](../design.md#the-owners-desktop-on-a-workstation-planned) is written at join and removed at leave.

### Joining

- **`l8s node token`**, run by an admin from any computer with kubectl, creates a bootstrap token that expires in 30 minutes. Its output bundles the registry's CA.
- **`l8s join`**, on the host:
  1. reads the token from standard input or a file, never the command line;
  2. lists the privileged components that will run on the host, which make cluster admins root there, and names the escape risk: an escape from an engine or agent on the host could reach the owner's home directory, SSH keys, and VPN credentials. The owner accepts, or the join stops;
  3. writes the conformance facts (below) and sysctl drop-ins (`kernel.yama.ptrace_scope` of 1 or more, and KSM off), and refuses a clock offset over 1 s;
  4. writes containerd's registry configuration;
  5. runs K3s's install script, pinned by SHA-256, at the cluster's exact version, with `--with-node-id` and the taint `l8s.io/unadmitted:NoSchedule`;
  6. leaves the token file in place, readable only by root. K3s's agent reads it at every start and waits if it's gone, and the token expires harmlessly, since after the join the agent uses its own credentials.

An admission policy requires that taint on every new Node, so nothing lands on a host until an admin admits it. Another refuses pods created by nodes themselves (static pods) in every Lemonnetes namespace, with a test that fails when a Lemonnetes namespace is missing from the list; it isn't cluster-wide, which would refuse kubeadm's and RKE2's own control-plane static pods.

### Conformance

Node Feature Discovery's built-in sources (kernel, kconfig, swap, SMT, RDT, and the OS release), plus a feature file the join writes (ptrace scope, KSM, time sync, and GPU memory), become labels, and NodeFeatureRules taint a host until it conforms. `k3s check-config` covers the kernel's configuration. Each kind of host has its own expected values. Lemonnetes writes no pass-or-fail code of its own.

nfd-worker's ServiceAccount can write any node's NodeFeature, so root on one host could clear another host's conformance taint. So either each node writes its own facts with its kubelet credential, or an admission policy binds each NodeFeature to the writer's node name.

For a Strix Halo, the expected values start from AMD's ROCm 7.2 documentation: kernel 6.18.4 or later, and a BIOS carve-out of 0.5 GB, with GTT raised through `amd-ttm` or `pages_limit`.

### Pausing and leaving

- **Pause:** the owner says "not now". The host is cordoned and its engine pods drained, freeing GPU memory; if a node's own credential can't do that, the owner sets an `l8s.io/paused` label, and a privileged controller drains that host's engine pods. Engines' affinity requires the label absent, but that only keeps new engine pods off: Kubernetes doesn't evict running pods when a node label changes (`IgnoredDuringExecution`).
- **Sleep:** the kubelet's graceful shutdown doesn't cover sleep, so the host holds a logind sleep delay lock and pauses before it sleeps. `shutdownGracePeriod` stays at 5 s or less, since above logind's 5 s delay the kubelet raises it and delays the owner's sleep. Pausing also matters beyond the host: in a small cluster, the node lifecycle controller stops evicting once more than 2 nodes and 55% of them are NotReady, so sleeping workstations, or departed Nodes nobody deleted, can stop evictions everywhere.
- **`l8s leave`:** refuses while local volumes are bound; deletes its own Node with its own credential (an admission policy limits that right to the node's own object); runs K3s's uninstall script; wipes pod logs, containerd's state, core dumps, and swap; and rotates its trust group's Lemonade key, since the departed host knew it. It reboots to clear GPU memory only once a test shows that a reboot clears it on a Strix Halo.

### Where everything runs

- **The gateway, the registry, and the control plane** run on one always-on host, with a stable name through DNS or kube-vip.
- **Engines** run on any admitted host trusted for every tag of their label. One Lemonade runs per GPU; [engine pods](engine-pods.md) covers how engines share it.
- **Agents and the download Job** run only on always-on hosts, never on a workstation, and off the control-plane host once there are two always-on hosts.
- **A Lemonade key per trust group,** in its own Secret, rotated when a host leaves the group.

The gateway dials the address of the engine endpoint that control verified, on the engine's host, never the engine's Service name, which could reach a pod that became ready on another node before control's watch saw it. A stream to a host that slept ends through the stream's read deadline: on chat completions and the Responses API, Lemonade sends a comment every second while a response is open, so 10 seconds with no bytes ends the stream as truncated, and on the Messages API, which Lemonade leaves silent while the engine reads the prompt, 10 minutes do ([live cuts](live-cuts.md#honest-endings)). The gateway opens a new connection for each request, so no idle connection waits on a host that slept, and `TCP_USER_TIMEOUT` bounds a request whose bytes the host never acknowledges. The gateway answers a label with no ready engine with a 503 that says why: every trusted host asleep, a host still pulling, or none trusted.

### The front door on a LAN

K3s's ServiceLB publishes node addresses, so the front door's address vanishes when its host sleeps. The front door is pinned to wired, always-on hosts, with ServiceLB's `enablelb` and `lbpool` node labels, MetalLB in L2 mode, or kube-vip; MetalLB documents ARP failures over Wi-Fi. The stable name comes from DNS, since corporate networks often filter mDNS.

The ports to open between hosts: TCP 6443, 10250, 2379–2380, and 5001 (Spegel), and UDP 8472 and 51820–51821.

### Models as images

In the first release, a download Job fetches models and engine builds into Lemonade's volume on the one host, and Lemonade runs offline ([design.md](../design.md#lemonade-never-reaches-the-internet-on-main)). With several hosts, the same Job packs each file as one uncompressed layer at Hugging Face's cache layout (GNU tar and the ORAS CLI, an estimated 40 lines of shell), and pushes the image to zot, a registry on the control-plane host. Hosts mount models, and the llama.cpp build, as read-only image volumes kept in containerd, and pull them from LAN peers through Spegel, then from zot. Each pod still checks every file against its pin before Lemonade starts, which also catches a mount that came up empty.

Packs are reproducible (GNU tar with sorted names, a zero mtime, and numeric root ownership), and the Job and the tag are named by the hash of the pins. The layer is uncompressed because gzip cost more to decompress than it saved on a 1 GbE LAN ([the evidence](#the-evidence)). An image costs about twice the model's size on a host's disk: Spegel's blob plus the unpacked snapshot (inferred).

A new model changes Lemonade's pod template, so every host's Lemonade restarts at once and waits in image-pull backoff until the image is in zot. So the Job pushes before values reference the model, and exits early when the tag exists.

Only the Job reaches the internet, as in the first release. The registry's egress is capped with the `kubernetes.io/egress-bandwidth` annotation, so a late joiner's pull doesn't crowd prompts off the control-plane host's network link. Dragonfly takes over near 30 hosts.

ModelPack and KitOps artifacts don't fit: containerd mounts a pure OCI artifact, the kind an ORAS push makes by default, empty ([containerd issue 11381](https://github.com/containerd/containerd/issues/11381), open).

Image volumes are GA in Kubernetes 1.36, so the chart's minimum moves to 1.36, and on K3s to v1.36.2: K3s v1.36.1 mounts image volumes empty, and a K3s maintainer believes v1.36.2, with containerd 2.3.2, supports them, which isn't tested ([k3s issue 14323](https://github.com/k3s-io/k3s/issues/14323)).

### The control-plane host

One K3s server, with `--cluster-init`, `--embedded-registry`, `--flannel-backend=wireguard-native` so prompts cross the LAN encrypted, off-host etcd snapshots (`--etcd-s3`), and `--secrets-encryption`. Root on that host reads etcd (every key's hash and every Secret), the CA, and the gateway's memory (every label's conversations in flight), so its owner, if it has one, is a cluster admin in effect. Teams that want the trust assumptions to hold as written put the control plane on a server, or on an admin's own workstation.

When that host is down, so is the front door. If only K3s stops, the gateway serves from its caches until control fails closed at 80 s. Meanwhile KEDA can't scale engines, nothing enforces [agent runs' 8-hour bound](firecracker-agents.md#the-supervisor-and-the-runs-bounds), nothing is evicted, and hosts pull only what Spegel peers hold. Recovery and restore times aren't measured.

### Upgrades and credentials

K3s rotates its own token, certificates, and encryption keys with `k3s token rotate`, `k3s certificate`, and `k3s secrets-encrypt`; none was run on the prototype. Nothing yet rotates `HF_TOKEN`, zot's password, the gateway's CA, or WireGuard keys.

K3s upgrades through system-upgrade-controller: the server first, then agents one at a time, cordoned, not drained. AMD's device-plugin DaemonSet tolerates only `CriticalAddonsOnly`, so it doesn't run on a host that still carries the admission or conformance taints.

### Distribution-neutral first

The join, `k3s check-config`, and the server's flags are K3s's. The pieces that work on any distribution come first: zot or a standalone Spegel, NetworkPolicy, and the network plugin's own encryption.

### Checked instead

- **Superfluid v0.2.2** replaces Lemonade as the engine front, shares one fleet token with no TLS by default, and shares caches across keys.
- **Lemonade Nexus** ([Lemonade PR 3930](https://github.com/lemonade-sdk/lemonade/pull/3930)) routes by model only, with no labels, and its hosts aren't Kubernetes nodes.
- **GPUStack** lists no gfx1151, and needs privileged mode and the Docker socket for GGUF.
- **A cluster per host, federated through SPIRE,** built on the prototype: deleting the federation relationship left the peer trusted (169 of 169 handshakes over 70 s), and open connections survived removing the bundle.

## Tests

A CI job runs a K3s server and two K3s agents in containers, joined with a real token:

- each host pulls only its trust group's images, first from zot, then from a peer, and a second pack gives the same digest;
- keys reach engines on both hosts; a host that labels itself gets no engine; a tag label its owner isn't cleared for is refused;
- the Job reaches the internet on 443, and Lemonade doesn't; a pod other than the gateway can't reach Lemonade on another host;
- pausing one host keeps a label served on two hosts working, and a label on one host gets the descriptive 503, then recovers;
- a host deletes its own Node, its streams end, and it can't delete another;
- a host restarts after its join token expires;
- `helm upgrade --wait` finishes with a host paused, and a request to a paused host ends within its deadline;
- a third host joins during a replayed trace, with no errors, and serves within a set time;
- the restore drill passes.

On hardware: two Strix Halos, and a discrete-GPU host for its own conformance values.

## The evidence

On a prototype, with K3s v1.37.2 on two Strix Halos over 1 GbE (single runs unless noted):

| Step | Time |
| --- | --- |
| Create a join token | 0.46 s |
| Join to Node Ready | 8.4 s |
| A new host's first answer | 180 s, 158.5 s of it pulling a 17.4 GB model from a peer |
| Pack Qwen3-30B-A3B Q4_0 (17.4 GB) as one layer | 32–40 s each; three packs on two hosts gave the same digest |
| A stopped host restarted, to Node Ready | 4.5 s (two runs) |
| A stopped host restarted, to its first answer | 23.7–23.9 s (two runs) |

When a host was stopped under load with `k3s-killall.sh` (two runs), the prototype gateway's own check, a TCP connect to the engine's port plus Lemonade's `/live` every 500 ms, ended that host's 3 streams as truncated 0.9 s after the stop, and every queued and new request ran on the other host. The Node went NotReady 46–48 s after the stop, as kube-controller-manager's 50 s grace period predicts, and a deleted Node's endpoints stayed ready for 1 minute or more, so the gateway keeps its own check and read deadline.

On restart, the host rejoined with its join token expired. On K3s v1.37.2, an agent whose token file was deleted waited for it at start ("Waiting for file ... to be created"), so the join leaves the file. The kubelet admitted the old engine pod before the GPU device plugin had registered again, and failed it with `UnexpectedAdmissionError`; the ReplicaSet's replacement served, but a bare pod stays Failed.

Over 1 GbE, a Docker-built 16.6 GB gzip image of the model took 191 s to pull, about 55 s of it decompressing, against 158 s for the 17.4 GB uncompressed pack (one run each).

A second host gave 2.08× and 2.11× the agent throughput (two runs each), under an agent load with no pauses that saturated the engine. Both are above 2×, which suggests the one-engine runs were also bound by their slots, 16 sessions on 4 slots against 8; and the two hosts ran different kernels.

Spegel didn't advertise images imported before a host joined, so a late joiner got 404 from it for more than 11 minutes. That's why zot holds every image.

## Open questions

- How a host's trust-group label stays consistent with its tag labels; one option makes the group's name its sorted tag set, checked by the Node policy.
- Nothing refuses `l8s-always-on` on a Node that has an owner, which would put agents under that owner's root; one option splits the label.
- Conformance is what a host reports about itself; attesting it with a TPM is deferred.
- How the join asks the owner's consent again when an upgrade adds a privileged component.
- Spegel "assumes an equal level of privilege and trust between all cluster members": an image one host pulled is readable from every host, and every host learns which images each host holds. That conflicts with each host pulling only its trust group's images.
- How to catch a clock corrected after join: WireGuard drops handshakes whose timestamp isn't newer than the last, so a host whose clock ran ahead stalls for up to that offset while its kubelet stays Ready.
- Where the registry's certificate comes from, since the gateway's CA is constrained to the gateway's names; a separate long-lived CA under the control-plane host's stable name is the leading option.
- Whether zot accepts mTLS reads and password writes in one configuration, and whether its images are signed.
- Whether a node's own credential may cordon its Node and evict its pods; NodeRestriction already refuses a node changing its own taints.
- Whether image volumes work on Rancher Desktop's containerd.
- How fast Node Feature Discovery restores an extended resource that the kubelet zeroed.
- Whether a reboot clears GPU memory on a Strix Halo: a test writes a nonce to GPU memory, reboots, and searches for it.

## What brings it in

A second host joining.
