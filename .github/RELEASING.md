# Releasing Lemonnetes

## 1. Prepare

Open [Chart.yaml](../deploy/chart/lemonnetes/Chart.yaml) in GitHub's editor, set `version` to the next alpha, such as `0.1.1-alpha` for fixes or `0.2.0-alpha` for a breaking change, and commit it to a new branch, which starts a pull request. On that branch, replace the old version with the new one everywhere in the README and the [playbooks](../docs/playbooks): in each `--version` of the chart, each `releases/download/v<version>/` of the CLI, the `--branch v<version>` that the [agents playbook](../docs/playbooks/agents-with-coder.md) clones, and the files and tags that [Verify a release](../docs/playbooks/lemonade-on-kubernetes.md#verify-a-release) names.

Check: the pull request changes only Chart.yaml's `version` and those lines, and **Checks** passes. It fails if any of them differs from Chart.yaml's version, if the new one isn't an alpha newer than the latest release, or if the README or a playbook installs or upgrades from `deploy/chart`, which readers without a clone don't have. The pull request's **Release** run builds every file the release publishes, and publishes nothing, as does **Run workflow** on the Release workflow, from any branch.

Before that pull request, bring up to date, in a pull request of their own, the pins Dependabot can't, each with the checksum or digest beside it: the downloaded binaries' checksums (Helm, kind, k3d, cargo-deny, cargo-about, zig, cargo-zigbuild, cargo-auditable, and typos); the cert-manager, agent-sandbox, and local-path-provisioner manifests and the images CI pins in them; and the CLI's `K3S_VERSION`, `K3S_INSTALL_SH_SHA256`, and `DEVICE_PLUGIN_*` constants, with the playbooks' copies. CONTRIBUTING's [Pinned versions](CONTRIBUTING.md#pinned-versions) says where each lives; the images in [the pins file](pins/Dockerfile) come from Dependabot.

## 2. Merge

The release notes are generated at the merge, from the pull requests merged since the last release, so first label any that break something `breaking`, security fixes `security`, and fixes `bug`. Merge when the checks pass.

Check: **Releases** has a draft, `v<version>`, marked **Pre-release**, with notes that start with the alpha warning and ten files attached: the chart, `lemonnetes-<version>.tgz`; the `l8s` CLI for Linux, macOS, and Windows, each on amd64 and arm64; `NOTICES.html`, the licenses of the third-party code in the gateway and the CLI; `sources-<version>.tar`, the source of the docs fetcher's image's copyleft code; and `SHA256SUMS`. The chart pins the gateway's image and the docs fetcher's, each built for amd64 and arm64, by digest. The run drafts nothing if Trivy finds a HIGH or CRITICAL vulnerability with a fix in either image or the CLI, or if cargo-deny finds an advisory, a license, or a source it denies in the crates; updating the docs fetcher's pins in `deploy/docs-fetch`, or the crates in `crates/Cargo.lock`, as Dependabot proposes, fixes it. It drafts nothing either while [sources.txt](../deploy/docs-fetch/sources.txt) lists sources at other versions than the image's lxml and Debian packages; the run's error names the versions to list.

## 3. Publish

Edit the draft. Below the warning, say in a few lines what changed for people who run Lemonnetes, above the generated list; the first release has no list, so its lines say what it includes. For a breaking change, add the upgrade steps and the expected downtime there too. Keep the warning first and **Set as a pre-release** ticked. Then **Publish release**. In the **Release** run that starts, choose **Review deployments**, then **Approve and deploy**.

The run builds every file again from the tag, and stops unless each matches the draft's byte for byte. It doesn't run Trivy or cargo-deny again: they passed these same bytes at the draft, and an advisory published since then would only leave a public release without its chart and images. The weekly **Check** run reports such advisories in the crates. Then it pushes the chart, the gateway's image, and the docs fetcher's image to ghcr.io, and attests them and the CLI.

Check: the run passes; the README's download URLs answer, as `curl -fsSIL -o /dev/null https://github.com/lemonade-sdk/lemonnetes/releases/download/v<version>/l8s-linux-amd64` and the same for `l8s-windows-amd64.exe` show, since they return 404 until the release is published; and [Verify a release](../docs/playbooks/lemonade-on-kubernetes.md#verify-a-release) succeeds.

## After the first release

Make the packages public: in the organization's **Packages**, open **charts/lemonnetes**, then **Package settings → Change visibility → Public**, which can't be undone, and do the same for **l8s-gateway** and **l8s-docs-fetch**. Check that `helm pull oci://ghcr.io/lemonade-sdk/charts/lemonnetes --version 0.1.0-alpha`, `docker pull ghcr.io/lemonade-sdk/l8s-gateway:0.1.0-alpha`, and `docker pull ghcr.io/lemonade-sdk/l8s-docs-fetch:0.1.0-alpha` work on a computer that isn't logged in to ghcr.io.

## When something goes wrong

- **Wrong version, before merging:** fix it on the pull request's branch, or close the pull request and delete its branch.
- **Wrong version, after merging:** delete the draft, revert the release pull request, and prepare again.
- **Missing labels:** add them, delete the draft, and re-run the merge commit's **Release** run.
- **A failed Release run after publishing:** follow its error, then re-run the failed jobs. A published release can't change, so if the release itself is wrong, or a file built from the tag differs from the draft's, which re-running can't fix, release the next patch.
