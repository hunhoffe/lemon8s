# Releasing Lemonnetes

## 1. Prepare

Open [Chart.yaml](../deploy/chart/lemonnetes/Chart.yaml) in GitHub's editor, set `version` to the next alpha, such as `0.1.1-alpha` for fixes or `0.2.0-alpha` for a breaking change, and commit it to a new branch, which starts a pull request. On that branch, set the `--version` in the README's `helm install` command, in Try it's step 2, to the same version.

Check: the pull request changes only those two lines, and **Checks** passes. It fails if the two versions differ, or if the new one isn't an alpha newer than the latest release.

## 2. Merge

The release notes are generated at the merge, from the pull requests merged since the last release, so first label any that break something `breaking`, and fixes `fix`. Merge when the checks pass.

Check: **Releases** has a draft, `v<version>`, marked **Pre-release**, with `lemonnetes-<version>.tgz` attached and notes that start with the alpha warning.

## 3. Publish

Edit the draft. For a breaking change, add the upgrade steps and the expected downtime below the warning. Keep the warning first and **Set as a pre-release** ticked. Then **Publish release**. In the **Release** run that starts, choose **Review deployments**, then **Approve and deploy**.

Check: the run passes, and [Verify a release](#verify-a-release) succeeds.

## After the first release

Make the package public: in the organization's **Packages**, open **charts/lemonnetes**, then **Package settings → Change visibility → Public**, which can't be undone. Check that `helm pull oci://ghcr.io/lemonade-sdk/charts/lemonnetes --version 0.1.0-alpha` works on a computer that isn't logged in to ghcr.io.

## Verify a release

Users verify a chart before installing it, with the [GitHub CLI](https://cli.github.com) signed in by `gh auth login`:

```bash
version=0.1.0-alpha
helm pull oci://ghcr.io/lemonade-sdk/charts/lemonnetes --version "$version"
gh attestation verify "lemonnetes-$version.tgz" --repo lemonade-sdk/lemonnetes \
  --signer-workflow lemonade-sdk/lemonnetes/.github/workflows/release.yml --source-ref "refs/tags/v$version"
```

Then install it with the README's [Try it](../README.md#try-it) steps, with `"lemonnetes-$version.tgz"` in place of `oci://ghcr.io/lemonade-sdk/charts/lemonnetes --version <version>`, so Helm installs the file you verified.

Verifying protects users from a chart that didn't come from an admin's release: only the Release workflow, run for a `v*` tag, makes these attestations. That rests on this repository's settings: only admins can create `v*` tags, a published release can't change, and the `release` environment needs an admin's approval.

## When something goes wrong

- **Wrong version, before merging:** fix it on the pull request's branch, or close the pull request and delete its branch.
- **Wrong version, after merging:** delete the draft, revert the release pull request, and prepare again.
- **Missing labels:** add them, delete the draft, and re-run the merge commit's **Release** run.
- **A failed Release run after publishing:** follow its error, then re-run the failed jobs. A published release can't change, so if the release itself is wrong, release the next patch.
