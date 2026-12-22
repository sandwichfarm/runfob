# Building the worker and toolkits

Use a disposable Debian 13 builder. Native amd64 is the release target. For a development build on arm64, register an amd64 interpreter with binfmt_misc first. The builder needs root for mmdebstrap, chroot and mount namespaces. No GitHub token or runner credentials are needed.

Run from the repository root.

```sh
sudo apt-get update
sudo apt-get install -y apt bash ca-certificates coreutils curl debian-archive-keyring dpkg findutils gpg gzip mmdebstrap mount python3 squashfs-tools tar util-linux xz-utils zstd
sudo os/packs/build.sh --out artifacts
```

Use `--only worker,node` to build a subset. Each invocation first resolves a fresh worker package set. Every optional kit resolves its Debian dependencies independently against that set. Rust includes a C linker, so a Rust job can run with the native kit disabled.

| Image | GitHub label | Contents |
| --- | --- | --- |
| worker | `runfob` | GitHub Actions runner, Git, Bash, curl, certificates, Python interpreter and archive tools |
| node | `node24` | Node.js 24, npm, pnpm and Yarn |
| python | `python313` | pip, venv and uv for Python 3.13 |
| rust | `rust1100` | Rust 1.100, Cargo, rustfmt, Clippy and a linker |
| native | `native` | GCC, G++, Make, CMake and pkg-config |

The host mounts the selected SquashFS images as read-only OverlayFS lower layers in `native:rust:python:node:worker` order, omitting unused kits. The slot's PATH starts with `/opt/node/bin:/opt/rust/bin:/usr/local/bin:/usr/bin:/bin`. Only the per-slot copy of the runner directory is writable. Home, temporary files and workspaces use the slot's volatile storage.

## Release inputs

The default archive date in [build.py](./build.py) applies to both Debian and its security archive. Use the same `RUNFOB_SNAPSHOT=YYYYMMDDThhmmssZ` for the host, packs and their corresponding sources. Only [dated snapshots](https://snapshot.debian.org/) allow expired index dates. APT still requires signatures from Debian's archive keyring. For development, `RUNFOB_SNAPSHOT=live` follows the current signed repositories. Set `SOURCE_DATE_EPOCH` to normalize SquashFS timestamps to a specific Unix time. The default is zero.

[The lock file](./sources.lock.json) records the exact URLs and SHA-256 values for upstream archives and supplemental notices. Review pin changes against the [runner release](https://github.com/actions/runner/releases), [Node.js release checksums](https://nodejs.org/dist/latest-v24.x/SHASUMS256.txt), [Rust distribution manifest](https://static.rust-lang.org/dist/channel-rust-stable.toml), [uv release](https://github.com/astral-sh/uv/releases) and npm registry integrity records for [pnpm](https://registry.npmjs.org/pnpm) and [Yarn](https://registry.npmjs.org/@yarnpkg%2fcli-dist). Pin matching upstream sources. When the runner changes, check its bundled .NET version in `bin/Runner.Listener.runtimeconfig.json` and update runtime notices. Refresh labels when compatibility changes.

## Published files

For each component, the builder emits a sector-aligned `.squashfs` image under 2 GiB and `.json` release metadata with its size, digest, version and label. It also emits `.sbom.json` in CycloneDX 1.5 format, a `.licenses.tar.gz` archive and a `.sources.tsv` list of Debian source package names and exact versions. Node's list is empty because its archives come directly from upstream.

Collect those lists and `host.sources.tsv` in one directory. The source publisher verifies the matching Debian source indexes, checks every downloaded file against its digest and groups shared files into archives below 1.8 GiB. Keep the generated `.sources.json` manifests and all numbered tar files with the release.

```sh
python3 -I os/packs/sources.py --input artifacts --out source-artifacts
```

For a partial build, pass the same `--only` selection to both commands. The source publisher also accepts `host`. It can run without root on Debian 13.

## Verification

Run the offline tests on Linux or macOS with Python 3.9 or newer. The archive check performs real downloads and extracts them in private temporary storage.

```sh
python3 -B -m unittest discover -s os/packs -p 'test_*.py'
shellcheck os/packs/*.sh
os/packs/build.sh --check-archives
```

A full image build decompresses the finished files with strict error handling. It tests each kit independently and then the whole selection in an offline mount namespace as UID 61001. The smoke test starts the listener with `--version`, creates a Python virtual environment and compiles and runs small Rust, C and C++ programs for the selected kits. It never requests GitHub registration. End-to-end dispatch, teardown and hardware boot require separate integration checks.
