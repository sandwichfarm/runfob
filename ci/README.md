# Release runfob

The [release workflow](../.github/workflows/release.yml) uses the version in [Cargo.toml](../Cargo.toml). A new version on `main` builds and publishes the CLI and live system together. A push that keeps the version reruns checks and redeploys the site with the existing signed downloads.

## Verify downloads

Use OpenSSL 3 or newer. Obtain the [public key](../signing/release.pub) from a checkout you trust. Check its raw Ed25519 bytes against a separately trusted copy of [the pin](../signing/public.hex). Anyone who can replace both the downloads and your verification key could impersonate the publisher.

From the repository root, download a complete release into a new directory. The source archives account for most of the download. For an ordinary installation the [setup CLI](../docs/install.md) fetches only the components you need.

~~~sh
set -eu
version=0.1.0
assets=$(mktemp -d)
gh release download "v$version" --repo sandwichfarm/runfob --dir "$assets"
for name in release.json SHA256SUMS; do
  openssl pkeyutl -verify -rawin -pubin -inkey signing/release.pub \
    -in "$assets/$name" -sigfile "$assets/$name.sig"
done
python3 -I ci/manifest.py --version "$version" --assets "$assets" --verify
~~~

Both OpenSSL calls must succeed. The last command reconstructs the exact manifest and list of checksums from the downloaded files. Stop if anything fails. Verify before running an installer or writing a drive.

The signed manifest describes seven components. The signed checksums also cover the installers, the five setup binaries, the manifest, notices and corresponding source archives. Firmware trust is separate. This release boots on [UEFI systems that permit unsigned EFI files](../docs/boot.md).

## Ship a change

1. Review the [security boundary](../SECURITY.md), pinned tools, source locks and [release notes](release-notes.md). Change the workspace version, update `Cargo.lock` and include tests. Keep the GitHub runner current.
2. Run [Checks](../.github/workflows/checks.yml). Linux measures the complete Rust workspace. macOS and Windows measure the setup crates. All three require zero uncovered lines and functions. The reports retain region counts. This build does not measure Rust branch coverage. The suite also exercises the installers, host, isolation, pack builder, QEMU harness, sites and offline design archive.
3. Merge the reviewed change into `main`. On the public repository, [Build](../.github/workflows/build.yml) compiles five CLI targets and runs the [image builders](builder.md). Signing runs in a separate job with only the two indexes. Four [boot suites](../tests/boot/USAGE.md) exercise the release bytes, including recovery, peripheral input and media failure.
4. The publisher creates a draft for the tested commit, checks the server’s asset inventory, downloads and hashes every file, then publishes. The [site workflow](../.github/workflows/site.yml) verifies the signed downloads again, builds Astro and VitePress, and checks both storage and public responses. The optional repository variable `RUNFOB_BLOG_URL` adds an HTTPS article link when the announcement is ready.
5. After deployment, [Verify published release](../.github/workflows/verify.yml) runs a clean install and a repeat install on all five targets. It checks all 128 USB plans and boots a base image in three modes with downloads enabled. Use a spare drive and a private test repository to validate physical hardware separately.

The workflow also runs when the repository becomes public. While private, a maintainer can dispatch **Release** explicitly on `main`. Hosted builds require runner minutes and temporary artifact storage. [Sign private preview](../.github/workflows/preview.yml) supports local builds without hosted jobs.

## Keep signing and deployment separate

| Setting | Scope |
| --- | --- |
| `RUNFOB_SIGNING_KEY` | PEM-encoded Ed25519 private key matching both public files in `signing/`. Available only to the signing step. |
| `BUNNY_STORAGE_PASSWORD` | HTTP storage password for the dedicated `runfob-sandwichfarm` zone. Only the uploader needs it. |
| `GITHUB_TOKEN` | Read access for checkout and downloads. Publication needs write access to contents. GitHub also [requires push access to see drafts](https://docs.github.com/en/rest/releases/releases#list-releases). |

Restrict edits to trusted workflow and build code. Anyone who can change and run a workflow with access to a secret can use it. Keep privileged builders disposable. Never put signing keys, runner credentials or user profiles in artifacts. A GitHub Actions secret cannot serve as a recoverable backup. Losing the signing key requires a new key and a new trust decision by operators.

## Sign a private preview

Use a clean checkout of the exact `main` commit with a matching workspace version. Build [the host, packs and sources](builder.md) and five [setup binaries](../install/generate.py). Put the outputs in one flat directory. Keep the empty `node.sources.tsv` in the builder’s input lists only. The release includes the Node source archive and `node.sources.json`. GitHub rejects zero-length uploads. Run the same checks as CI. Set `assets` to its absolute path.

~~~sh
set -eu
commit=$(git rev-parse HEAD)
version=$(python3 -I -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["workspace"]["package"]["version"])')
bash ci/rust-sources.sh "$assets"
python3 -I install/generate.py --version "$version" --assets "$assets" --out "$assets"
python3 -I ci/manifest.py --version "$version" --assets "$assets"
python3 -I ci/publish.py --unsigned --assets "$assets" --version "$version" --commit "$commit"
digest=$(openssl dgst -sha256 -r "$assets/SHA256SUMS" | cut -d' ' -f1)
gh workflow run preview.yml --ref main --field digest="$digest"
~~~

Provide a dedicated, disposable Linux x64 runner with the `runfob-signer` label, Python 3.11+, Git, OpenSSL 3+ and a recent GitHub CLI with `gh api --slurp`. Use a single-job registration. Keep it separate from the hosts that run builds. The job requires a private repository, a matching draft at its checkout commit, and the trusted checksum digest. It returns two public signatures in the job log. Retire the machine after that one job.

Set `run_id` to the successful preview run. On Linux x64 with QEMU and OVMF, test the exact signed payloads before publishing.

~~~sh
gh run view "$run_id" --log | python3 -I ci/receive.py --assets "$assets"
cargo build --locked --release --example boot-profile -p runfob-vault
cli="$assets/runfob-x86_64-unknown-linux-musl"
chmod +x "$cli"
bash ci/boot.sh all "$cli" target/release/examples/boot-profile "$assets" "$(mktemp -d)"
python3 -I ci/publish.py --publish --assets "$assets" --version "$version" --commit "$commit"
~~~

## Repeat a public check

These workflows use the reviewed `main` branch. The first builds unsigned assets without creating a tag. Supply the version in the workspace. The second tests the public [release](https://github.com/sandwichfarm/runfob/releases) and [website](https://runfob.sandwich.farm/) without publishing anything.

```sh
gh workflow run build.yml --ref main --field version=0.1.0
gh workflow run verify.yml --ref main
```

To repeat the 18 offline tests as well as the three public network boots, run `gh workflow run verify.yml --ref main --field full_boot=true`. The hosted Linux job downloads and verifies all seven components of the published image. Look for the `evidence-public` artifact on the workflow run. It contains the boot events, result files and offline screenshots.

For a single platform, run `python3 -I ci/check_install.py output` with a fresh output directory, Python 3.11 or later, curl and OpenSSL 3 on PATH. Windows also needs PowerShell 7. The check verifies the signed checksums before it runs a downloaded script. It uses a temporary install directory and leaves a verified CLI, signed indexes and copy of the planning data in `output`. The [network boot check](../tests/boot/USAGE.md#verify-public-downloads) uses a profile with invalid GitHub credentials.

## Verify a private preview

While the source repository is private, run [Verify published release](../.github/workflows/verify.yml) on a fresh Linux x64 or ARM64 machine. Use one job per registration. Give the worker the labels `self-hosted`, `linux`, `runfob-verify` and a unique label for this check. Keep it separate from the signing machine.

```sh
gh workflow run verify.yml --ref main --field label="$label"
```

The job has read access to repository contents. It checks the signed indexes against the two public installer scripts, installs the native Linux CLI twice into a temporary home and compares every published USB plan with that CLI. It then tests the Linux workspace, system scripts, website, docs and archived review. It can run without USB hardware or deployment credentials.

Preinstall the tools pinned in [Checks](../.github/workflows/checks.yml), Git, GitHub CLI, OpenSSL 3, Python 3.11+, jq, Node.js, a C compiler, libnm, cryptsetup and unzip. Install the Playwright browser dependencies for Chromium, Firefox and WebKit and the engines matching the site lockfiles. The verification user needs no administrative privileges. Retire the machine after the run. The native macOS and Windows jobs and the boot suites remain part of the [release workflow](../.github/workflows/release.yml).

## Check the website

The [site builder](site.mjs) combines Astro, VitePress, the planning guide and the two verified installers. The [planning API](https://runfob.sandwich.farm/docs/reference.html#planning-api) exposes public release information only. The site advertises search and AI input access in `robots.txt` and leaves model training unspecified.

The dedicated Bunny pull zone serves `runfob.sandwich.farm` over HTTPS with a 60-second cache and `/docs/404.html` as its custom 404. Keep the 404 status. Add `X-Content-Type-Options: nosniff` and these response rules when moving to a new zone.

| Resource | Response |
| --- | --- |
| `/get`, `/ps` | `text/plain` |
| `*.md` | `text/markdown` |
| `/.well-known/ai-catalog.json` | `application/ai-catalog+json` |
| `/.well-known/api-catalog` | `application/linkset+json` with the [RFC 9727 profile](https://www.rfc-editor.org/rfc/rfc9727.html#section-4.2) |
| `/api/openapi.json` | `application/vnd.oai.openapi+json` |
| `/api/v1/plans.json` | `application/json` |

Allow cross-origin GETs on the public planning API, its schema and API catalog. For each canonical page, including both indexes, match its exact path **and** an explicit Markdown preference in `Accept`. Send a temporary 302 to the matching `.md` file. Keep ordinary browsers and wildcard requests on HTML. Use `Vary: Accept, Accept-Encoding` on both representations. When adding a guide, add its redirect rule too.

The deployment checks every file against the build, exercises the redirects and verifies the 404. To repeat that check locally with the exact deployed output, run `python3 -IB ci/check_site.py "$site"`.

## Recover a failed release

- **Interrupted upload** — retry with the exact same assets and commit. The publisher rechecks every existing asset. A conflicting draft, tag or digest stops publication. Investigate before discarding any draft.
- **Site failure** — rerun the deployment with the same published version. The site uses the signed scripts from that release. A failed transfer can leave a mix of old and new static files, so confirm the public hashes again.
- **Published defect** — ship a corrected version with fresh signatures. Leave the old tag and downloads intact. Operators can [return to a known working USB](../docs/update.md).
- **Suspected key exposure** — stop publication and follow the [security policy](../SECURITY.md). Rotate the affected credentials and distribute a new public pin through a trusted channel before resuming.
