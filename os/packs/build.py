"""Build the read-only runfob worker and optional amd64 tool layers."""

import argparse
import base64
import gzip
import hashlib
import json
import os
import re
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path
from urllib.parse import quote

HERE = Path(__file__).resolve().parent
SOURCES = json.loads((HERE / "sources.lock.json").read_text())
SNAPSHOT = "20261220T000000Z"
BUNDLES = {
    "worker": ("runner",),
    "node": ("node", "pnpm", "yarn"),
    "python": ("uv",),
    "rust": ("rustc", "rust-std", "cargo", "clippy", "rustfmt"),
    "native": (),
}
LABELS = {
    "worker": "runfob",
    "node": "node24",
    "python": "python313",
    "rust": "rust1100",
    "native": "native",
}
# The slot launcher itself needs Python. Only pip, venv and uv are optional.
BASE = (
    "bash",
    "ca-certificates",
    "coreutils",
    "curl",
    "debian-archive-keyring",
    "git",
    "gzip",
    "jq",
    "libatomic1",
    "libicu76",
    "libkrb5-3",
    "liblttng-ust1t64",
    "libssl3t64",
    "libstdc++6",
    "libunwind8",
    "python3",
    "tar",
    "unzip",
    "xz-utils",
    "zip",
    "zlib1g",
    "zstd",
)
# Rust includes the linker and C headers, even if the native pack is absent.
EXTRA = {
    "python": ("python3-pip", "python3-venv"),
    "rust": ("gcc", "libc6-dev"),
    "native": ("build-essential", "cmake", "pkg-config"),
}
MOUNT_POINTS = (
    "run",
    "tmp",
    "var/tmp",
    "dev",
    "proc",
    "sys",
    "home/runner",
    "work",
    "opt/runfob",
    "opt/node",
    "opt/python",
    "opt/rust",
    "opt/native",
)


def run(*args, **kwargs):
    return subprocess.run(args, check=True, **kwargs)


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def fetch(pin, path):
    if not pin["url"].startswith("https://") or not re.fullmatch(
        "[0-9a-f]{64}", pin["sha256"]
    ):
        raise ValueError(f"invalid source lock for {path.name}")
    path.parent.mkdir(parents=True, exist_ok=True)
    run(
        "curl",
        "-q",
        "--fail",
        "--silent",
        "--show-error",
        "--location",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--retry",
        "4",
        "--connect-timeout",
        "30",
        "--max-time",
        "1200",
        "--output",
        path,
        pin["url"],
    )
    if sha256(path) != pin["sha256"]:
        raise ValueError(f"SHA-256 mismatch for {pin['url']}")


def unpack(archive, dest, strip=1):
    dest.mkdir(parents=True, exist_ok=True)
    run(
        "tar",
        "-xf",
        archive,
        "-C",
        dest,
        "--no-same-owner",
        "--no-same-permissions",
        f"--strip-components={strip}",
    )


def rust_component(archive, dest, doc):
    # Copy the pinned payload tree without executing installer scripts as root.
    extracted = archive.parent / "extracted"
    unpack(archive, extracted)
    component = (extracted / "components").read_text().strip()
    if not re.fullmatch("[a-z0-9_.-]+", component) or component.startswith("."):
        raise ValueError("unexpected Rust component name")
    payload = extracted / component
    for name in ("bin", "lib", "libexec", "share", "etc"):
        if (payload / name).is_dir():
            shutil.copytree(
                payload / name, dest / name, symlinks=True, dirs_exist_ok=True
            )
    for notice in [*extracted.glob("LICENSE*"), *extracted.glob("COPYRIGHT*")]:
        shutil.copyfile(notice, doc / notice.name)


def add_archives(bundle, root):
    for name in BUNDLES[bundle]:
        pin = SOURCES[name]
        print(f"  Verifying {name} {pin['version']}", flush=True)
        doc = root / "usr/share/doc" / f"runfob-{name}"
        doc.mkdir(parents=True, exist_ok=True)
        for notice in pin.get("licenses", []):
            fetch(notice, doc / Path(notice["url"]).name)
        with tempfile.TemporaryDirectory(dir=root.parent) as temp:
            path = Path(temp) / "archive"
            fetch(pin, path)
            if name == "runner":
                unpack(path, root / "opt/actions-runner", strip=0)
            elif name == "node":
                unpack(path, root / "opt/node")
            elif name in ("pnpm", "yarn"):
                unpack(path, root / "opt/node/lib/node_modules" / name)
                commands = (
                    {"pnpm": "pnpm.cjs", "pnpx": "pnpx.cjs"}
                    if name == "pnpm"
                    else {
                        "yarn": "yarn.js",
                        "yarnpkg": "yarn.js",
                    }
                )
                for command, script in commands.items():
                    (root / "opt/node/bin" / command).symlink_to(
                        f"../lib/node_modules/{name}/bin/{script}"
                    )
            elif name == "uv":
                unpack(path, root / "usr/local/bin")
            else:
                rust_component(path, root / "opt/rust", doc)


def repositories(snapshot, source=False):
    kind = "deb-src" if source else "deb"
    components = "main non-free-firmware" if source else "main"
    options = "signed-by=/usr/share/keyrings/debian-archive-keyring.gpg"
    if snapshot == "live":
        prefix = "https://deb.debian.org/{archive}"
    elif re.fullmatch(r"[0-9]{8}T[0-9]{6}Z", snapshot):
        options += " check-valid-until=no"
        prefix = "https://snapshot.debian.org/archive/{archive}/" + snapshot
    else:
        raise ValueError("RUNFOB_SNAPSHOT must be YYYYMMDDThhmmssZ or live")
    return [
        f"{kind} [{options}] {prefix.format(archive=archive)} {suite} {components}"
        for archive, suite in (
            ("debian", "trixie"),
            ("debian-security", "trixie-security"),
        )
    ]


def deb_component(name, version, arch, source="", digest=None):
    if arch not in ("all", "amd64"):
        raise ValueError(f"unexpected package architecture for {name}: {arch}")
    # Debian's source field omits the version when it matches the binary.
    parts = re.fullmatch(r"([a-z0-9.+-]+)(?: \(([^()\s]+)\))?", source or name)
    if not parts:
        raise ValueError(f"invalid source record for {name}")
    source_name, source_version = parts.groups()
    item = {
        "type": "library",
        "name": name,
        "version": version,
        "purl": f"pkg:deb/debian/{name}@{quote(version, safe='')}?arch={arch}&distro=trixie",
        "properties": [
            {"name": "runfob:source-package", "value": source_name},
            {"name": "runfob:source-version", "value": source_version or version},
        ],
    }
    if digest:
        item["hashes"] = [{"alg": "SHA-256", "content": digest}]
    return item


def bootstrap(worker, snapshot):
    run(
        "mmdebstrap",
        "--mode=root",
        "--variant=apt",
        "--architectures=amd64",
        "--format=directory",
        "--skip=cleanup/apt/lists",
        "--aptopt=Acquire::Retries 4",
        "--include=" + ",".join(BASE),
        "trixie",
        worker,
        *repositories(snapshot),
    )
    rows = subprocess.check_output(
        [
            "dpkg-query",
            f"--admindir={worker}/var/lib/dpkg",
            "--show",
            "--showformat=${Package} ${Version} ${Architecture} ${Source}\\n",
        ],
        text=True,
    )
    return [deb_component(*row.split(maxsplit=3)) for row in rows.splitlines()]


def deb_layer(bundle, worker, root):
    # Resolve each kit against exactly the same base. Download-only keeps the
    # worker dpkg database unchanged and avoids exposing another kit by accident.
    cache = worker / "var/cache/apt/archives"
    for old in cache.glob("*.deb"):
        old.unlink()
    # Foreign-architecture binfmt interpreters can require /proc/self/exe.
    # Mount this procfs in a disposable namespace so it cannot enter an image.
    run(
        "unshare",
        "--mount",
        "--pid",
        "--fork",
        "--propagation",
        "private",
        f"--mount-proc={worker}/proc",
        "chroot",
        worker,
        "apt-get",
        "-o",
        "Acquire::Retries=4",
        "--download-only",
        "--no-install-recommends",
        "--yes",
        "install",
        *EXTRA[bundle],
    )
    items = []
    for deb in sorted(cache.glob("*.deb")):
        row = subprocess.check_output(
            [
                "dpkg-deb",
                "--show",
                "--showformat=${Package} ${Version} ${Architecture} ${Source}",
                deb,
            ],
            text=True,
        )
        items.append(deb_component(*row.split(maxsplit=3), digest=sha256(deb)))
        run("dpkg-deb", "--extract", deb, root)
        deb.unlink()
    missing = set(EXTRA[bundle]) - {item["name"] for item in items}
    if missing:
        raise ValueError(f"missing packages for {bundle}: {sorted(missing)}")
    # dpkg-deb extracts files without running maintainer scripts. Provide the
    # compiler aliases normally created by Debian's update-alternatives.
    links = {"python": "python3"} if bundle == "python" else {"cc": "gcc"}
    if bundle == "native":
        links["c++"] = "g++"
    for alias, target in links.items():
        link = root / "usr/bin" / alias
        if not link.is_symlink() and not link.exists():
            link.symlink_to(target)
    return items


def prepare_worker(root):
    # Strip build-host identity, resolver state, devices, caches and logs.
    root.chmod(0o755)
    for name in (
        "dev",
        "run",
        "tmp",
        "var/tmp",
        "var/cache/apt",
        "var/lib/apt/lists",
        "var/log",
    ):
        if (root / name).exists():
            shutil.rmtree(root / name)
        (root / name).mkdir(parents=True)
    for name in MOUNT_POINTS:
        (root / name).mkdir(parents=True, exist_ok=True)
        if (root / name).is_symlink():
            raise ValueError(f"unexpected symlink at /{name}")
    for name in ("tmp", "var/tmp"):
        (root / name).chmod(0o1777)
    for name, value in (
        ("hostname", "runfob\n"),
        ("hosts", "127.0.0.1 localhost\n::1 localhost\n"),
        ("resolv.conf", ""),
        ("machine-id", ""),
    ):
        path = root / "etc" / name
        path.unlink(missing_ok=True)
        path.write_text(value)
    for name in ("etc/passwd", "etc/group", "etc/hosts", "etc/resolv.conf"):
        path = root / name
        if path.is_symlink() or not path.is_file():
            raise ValueError(f"missing regular file /{name}")
    for name in ("usr/bin/sudo", "usr/bin/docker"):
        if (root / name).exists():
            raise ValueError(f"unexpected worker program /{name}")


def strip_privileges(root):
    for base, directories, files in os.walk(root):
        for name in directories + files:
            path = Path(base) / name
            mode = path.lstat().st_mode
            if stat.S_ISLNK(mode):
                continue
            if not (stat.S_ISDIR(mode) or stat.S_ISREG(mode)):
                raise ValueError(f"unexpected special file {path.relative_to(root)}")
            if mode & (stat.S_ISUID | stat.S_ISGID):
                path.chmod(mode & ~(stat.S_ISUID | stat.S_ISGID))


def version(bundle, packages):
    if bundle in ("worker", "node", "rust"):
        return SOURCES[BUNDLES[bundle][0]]["version"]
    package = "gcc-14" if bundle == "native" else "python3.13"
    deb = next(item for item in packages if item["name"] == package)
    return deb["version"].split("-")[0]


def embedded_components(root):
    """Read dependency manifests bundled with the runner and Node.js."""
    items = {}

    def add(ecosystem, name, version):
        purl = f"pkg:{ecosystem}/{quote(name)}@{quote(version, safe='')}"
        return items.setdefault(
            purl, {"type": "library", "name": name, "version": version, "purl": purl}
        )

    runner = root / "opt/actions-runner"
    for path in sorted((runner / "bin").glob("*.deps.json")):
        for key, lib in json.loads(path.read_text())["libraries"].items():
            if lib["type"] not in ("package", "runtimepack"):
                continue
            name, version = key.rsplit("/", 1)
            item = add("nuget", name.removeprefix("runtimepack."), version)
            if lib.get("sha512"):
                digest = base64.b64decode(
                    lib["sha512"].removeprefix("sha512-"), validate=True
                )
                if len(digest) != 64:
                    raise ValueError(f"invalid package hash for {key}")
                item["hashes"] = [{"alg": "SHA-512", "content": digest.hex()}]
    runtimes = sorted((runner / "externals").glob("node*"))
    for node in [root / "opt/node", *runtimes]:
        for path in sorted((node / "lib/node_modules").rglob("package.json")):
            scope = path.parent.parent
            if scope.name.startswith("@"):
                scope = scope.parent
            if scope.name != "node_modules":
                continue
            package = json.loads(path.read_text())
            if package.get("name") and package.get("version"):
                add("npm", package["name"], package["version"])
    return [items[key] for key in sorted(items)]


def sbom(bundle, release, packages, snapshot):
    components = packages.copy()
    for name in BUNDLES[bundle]:
        pin = SOURCES[name]
        components.append(
            {
                "type": "application",
                "name": name,
                "version": pin["version"],
                "hashes": [{"alg": "SHA-256", "content": pin["sha256"]}],
                "externalReferences": [{"type": "distribution", "url": pin["url"]}],
            }
        )
    return {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "version": 1,
        "metadata": {
            "component": {
                "type": "operating-system" if bundle == "worker" else "application",
                "name": "runfob-" + bundle,
                "version": release,
            },
            "properties": [{"name": "runfob:debian-snapshot", "value": snapshot}],
        },
        "components": components,
    }


def metadata(bundle, release, image):
    size = image.stat().st_size
    if not 0 < size < 2**31 or size % 512:
        raise ValueError(f"invalid release size for {bundle}: {size}")
    return {
        "id": bundle,
        "version": release,
        "label": LABELS[bundle],
        "bytes": size,
        "filename": image.name,
        "sha256": sha256(image),
    }


def write_json(path, data):
    path.write_text(json.dumps(data, sort_keys=True, indent=2) + "\n")


def source_list(path, packages):
    entries = set()
    for package in packages:
        props = {field["name"]: field["value"] for field in package["properties"]}
        entries.add(
            props["runfob:source-package"]
            + "\t"
            + props["runfob:source-version"]
            + "\n"
        )
    path.write_text("".join(sorted(entries)))


def license_archive(root, output):
    def normalize(info):
        info.uid = info.gid = info.mtime = 0
        info.uname = info.gname = "root"
        return info

    with (
        output.open("wb") as stream,
        gzip.GzipFile(filename="", fileobj=stream, mode="wb", mtime=0) as gz,
        tarfile.open(fileobj=gz, mode="w") as archive,
    ):
        for base, directories, files in os.walk(root):
            directories.sort()
            for name in sorted(files):
                path = Path(base) / name
                relative = path.relative_to(root)
                if path.is_symlink():
                    continue
                if (
                    name.upper().startswith(
                        (
                            "LICENSE",
                            "LICENCE",
                            "COPYING",
                            "NOTICE",
                            "COPYRIGHT",
                            "THIRD-PARTY-NOTICES",
                        )
                    )
                    or "common-licenses" in relative.parts
                ):
                    archive.add(path, arcname=str(relative), filter=normalize)


def squash(root, stage, bundle, release, packages, snapshot):
    strip_privileges(root)
    source_list(stage / f"{bundle}.sources.tsv", packages)
    license_archive(root, stage / f"{bundle}.licenses.tar.gz")
    report = stage / f"{bundle}.sbom.json"
    write_json(
        report, sbom(bundle, release, packages + embedded_components(root), snapshot)
    )
    doc = root / "usr/share/doc" / f"runfob-{bundle}"
    doc.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(report, doc / "sbom.json")
    image = stage / f"{bundle}.squashfs"
    epoch = os.environ.get("SOURCE_DATE_EPOCH", "0")
    env = os.environ.copy()
    env.pop("SOURCE_DATE_EPOCH", None)
    run(
        "mksquashfs",
        root,
        image,
        "-noappend",
        "-no-progress",
        "-all-root",
        "-no-xattrs",
        "-comp",
        "zstd",
        "-b",
        "1M",
        "-mkfs-time",
        epoch,
        "-all-time",
        epoch,
        env=env,
    )
    # Test the complete image that will ship. Reuse its temporary tree to
    # keep the builder's peak disk usage bounded without allocating loop devices.
    shutil.rmtree(root)
    run(
        "unsquashfs",
        "-strict-errors",
        "-no-progress",
        "-dest",
        root,
        image,
        stdout=subprocess.DEVNULL,
    )
    write_json(stage / f"{bundle}.json", metadata(bundle, release, image))


def build(selected, out, work, stage, snapshot):
    worker = work / "worker"
    packages = {"worker": bootstrap(worker, snapshot)}
    for bundle in selected:
        root = work / bundle
        root.mkdir(exist_ok=True)
        if bundle != "worker":
            packages[bundle] = (
                deb_layer(bundle, worker, root) if bundle in EXTRA else []
            )
        add_archives(bundle, root)
    prepare_worker(worker)
    for bundle in selected:
        release = version(bundle, packages[bundle] + packages["worker"])
        squash(work / bundle, stage, bundle, release, packages[bundle], snapshot)
    run(
        "unshare",
        "--mount",
        "--net",
        "--pid",
        "--fork",
        "--propagation",
        "private",
        HERE / "smoke.sh",
        work,
        *selected,
    )
    for path in sorted(stage.iterdir(), key=lambda p: p.suffix == ".json"):
        path.replace(out / path.name)


def selection(value):
    names = value.split(",")
    if len(set(names)) != len(names) or not set(names).issubset(BUNDLES):
        raise argparse.ArgumentTypeError(
            "choose each of worker,node,python,rust,native at most once"
        )
    return [name for name in BUNDLES if name in names]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--out", type=Path, help="directory for SquashFS, metadata and SBOMs"
    )
    parser.add_argument(
        "--only",
        type=selection,
        default=list(BUNDLES),
        help="subset of worker,node,python,rust,native",
    )
    parser.add_argument(
        "--check-archives",
        action="store_true",
        help="verify and unpack upstream downloads in a temporary directory without root",
    )
    args = parser.parse_args()
    os.umask(0o022)
    if args.check_archives:
        if args.out:
            parser.error("--check-archives does not write release artifacts")
        with tempfile.TemporaryDirectory() as work:
            for bundle in args.only:
                add_archives(bundle, Path(work) / bundle)
        return
    if not args.out:
        parser.error("--out DIR is required")
    if sys.platform != "linux" or os.geteuid() != 0:
        parser.error("build on a disposable Debian 13 Linux builder as root")
    os.environ.update(DEBIAN_FRONTEND="noninteractive", LC_ALL="C", TZ="UTC")
    args.out.mkdir(parents=True, exist_ok=True)
    snapshot = os.environ.get("RUNFOB_SNAPSHOT", SNAPSHOT)
    with (
        tempfile.TemporaryDirectory(prefix="runfob-", dir="/var/tmp") as work,
        tempfile.TemporaryDirectory(prefix=".packs-", dir=args.out) as stage,
    ):
        build(args.only, args.out, Path(work), Path(stage), snapshot)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f"runfob packs: {error}")
