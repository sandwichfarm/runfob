# Building release images

Use a disposable amd64 Linux runner with Docker BuildKit and a trusted checkout. Host and pack assembly require privileged mount namespaces. Keep signing keys, runner credentials and user profiles off this machine.

Build the container from the repository root. The Dockerfile takes no local build inputs. Pass the checkout to each invocation as a read-only mount.

```bash
docker build --platform linux/amd64 --tag runfob-builder - < ci/builder.Dockerfile
```

Set `bins` to an absolute directory holding the Linux amd64 `runfob-host` and `runfob-console` executables. Each invocation needs its own empty output directory.

```bash
artifacts=$(mktemp -d)
mkdir "$artifacts"/{host,packs,lists,sources}
docker run --rm --privileged \
  -v "$PWD:/src:ro" -v "$bins:/bins:ro" -v "$artifacts/host:/out" runfob-builder host
docker run --rm --privileged \
  -v "$PWD:/src:ro" -v "$artifacts/packs:/out" runfob-builder packs

cp "$artifacts"/{host,packs}/*.sources.tsv "$artifacts/lists/"
docker run --rm --user "$(id -u):$(id -g)" \
  -v "$PWD:/src:ro" -v "$artifacts/lists:/lists:ro" \
  -v "$artifacts/sources:/out" runfob-builder sources
```

Host assembly checks the verity tree, both image digests, all three EFI entries, embedded initramfs contents and service configuration as an unprivileged user. The pack build tests the worker and selected toolkits before releasing them. The source job needs just the six TSV files, including the empty Node list. See the [pack build guide](../os/packs/BUILD.md) for output formats.

Run the image jobs on separate runners in CI. The anonymous volume at `/var/tmp` holds transient root filesystems. [Docker removes it with `--rm`](https://docs.docker.com/engine/storage/volumes/#named-and-anonymous-volumes). Source collection keeps at most four concurrent downloads and writes already-compressed source files directly into numbered tar archives. Avoid extra compression when uploading the image and source artifacts.

## Refreshing the builder

1. Check Docker's [official Debian image metadata](https://github.com/docker-library/repo-info/blob/master/repos/debian/remote/trixie-slim.md) and pin the new OCI index digest.
2. Update the [Debian snapshot](https://snapshot.debian.org/) timestamp in the Dockerfile and both OS builders. Set `SOURCE_DATE_EPOCH` to its Unix time. Refresh the bootstrap CA package URL and [ADD checksum](https://docs.docker.com/reference/dockerfile/#add---checksum) from that snapshot's signed package index. APT verifies the main and security indexes using Debian's archive keyring.
3. Build all three targets from a clean checkout and compare the resulting unsigned assets across clean builds before claiming byte-for-byte reproducibility.
