"""Publish the corresponding source archives for a completed runfob image build."""

import argparse
import os
import re
import subprocess
import sys
import tarfile
import tempfile
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.dont_write_bytecode = True
import build

IDS = ("host", *build.BUNDLES)
MAX_ARCHIVE = 1800 * 1024**2
APT_HELPER = "/usr/lib/apt/apt-helper"


def requirements(path):
    if path.is_symlink() or not path.is_file():
        raise ValueError(f"missing regular source list {path.name}")
    result = set()
    for line in path.read_text().splitlines():
        if not re.fullmatch(r"[a-z0-9][a-z0-9.+-]+\t[0-9a-zA-Z.+:~-]+", line):
            raise ValueError(f"invalid source package record in {path.name}")
        result.add(tuple(line.split("\t")))
    if not result and path.name != "node.sources.tsv":
        raise ValueError(f"empty source package list {path.name}")
    return result


def source_indexes(work, snapshot):
    apt = work / "apt"
    lists = apt / "lists"
    (lists / "partial").mkdir(parents=True)
    (apt / "cache").mkdir()
    sources = build.repositories(snapshot, source=True)
    (apt / "sources.list").write_text("\n".join(sources) + "\n")
    # Keep the builder's regular APT configuration, indexes and cache untouched.
    (apt / "empty.d").mkdir()
    (apt / "empty.conf").touch()
    config = apt / "apt.conf"
    config.write_text(
        f'Dir::Etc::parts "{apt}/empty.d";\nDir::Etc::main "{apt}/empty.conf";\n'
    )
    env = dict(os.environ, APT_CONFIG=str(config), LC_ALL="C")
    build.run(
        "apt-get",
        "-o",
        f"Dir::Etc::sourcelist={apt}/sources.list",
        "-o",
        f"Dir::Etc::sourceparts={apt}/empty.d",
        "-o",
        f"Dir::State::lists={lists}",
        "-o",
        f"Dir::Cache={apt}/cache",
        "-o",
        "APT::Update::Error-Mode=any",
        "-o",
        "Acquire::Retries=4",
        "-o",
        "Acquire::Languages=none",
        "update",
        env=env,
    )
    for index in sorted(lists.glob("*_source_Sources*")):
        archive = 1 if "_dists_trixie-security_" in index.name else 0
        mirror = sources[archive].split("] ", 1)[1].split()[0]
        yield index, mirror


def source_record(fields, base_url):
    files = []
    directory = fields["Directory"]
    if not re.fullmatch(
        r"pool/(?:[A-Za-z0-9][A-Za-z0-9+.-]*/)*[A-Za-z0-9][A-Za-z0-9+.-]*", directory
    ):
        raise ValueError("unexpected Debian source directory")
    for line in fields["Checksums-Sha256"].splitlines():
        digest, size, name = line.split()
        if not re.fullmatch("[a-f0-9]{64}", digest) or not re.fullmatch(
            r"[A-Za-z0-9][A-Za-z0-9_.+~-]*", name
        ):
            raise ValueError("invalid Debian source file")
        files.append(
            {
                "path": f"debian/{name}",
                "url": f"{base_url}/{directory}/{name}",
                "sha256": digest,
                "bytes": int(size),
            }
        )
    if not files or not any(item["path"].endswith(".dsc") for item in files):
        raise ValueError("incomplete Debian source package")
    return {"package": fields["Package"], "version": fields["Version"], "files": files}


def parse_index(lines, needed, base_url):
    # Parse only the fields used for retrieval. The complete trixie index can
    # occupy hundreds of MiB once decompressed.
    names = {package for package, _ in needed}
    fields = {}
    checksums = False
    for line in lines:
        if line.startswith("Package: "):
            name = line[9:].strip()
            fields = {"Package": name} if name in names else {}
        elif fields:
            if not line.strip():
                key = (fields["Package"], fields["Version"])
                if key in needed:
                    yield key, source_record(fields, base_url)
                fields = {}
            elif checksums and line.startswith(" "):
                fields["Checksums-Sha256"] += line
            elif line.startswith(("Version: ", "Directory: ")):
                key, value = line.split(": ", 1)
                fields[key] = value.strip()
        if fields and line.startswith("Checksums-Sha256:"):
            checksums = True
            fields["Checksums-Sha256"] = ""
        elif not line.startswith(" "):
            checksums = False
    if fields and (fields["Package"], fields["Version"]) in needed:
        yield (fields["Package"], fields["Version"]), source_record(fields, base_url)


def resolve(work, snapshot, needed):
    records = {}
    if not needed:
        return records
    for index, mirror in source_indexes(work, snapshot):
        with subprocess.Popen(
            [APT_HELPER, "cat-file", index],
            stdout=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            errors="replace",
        ) as process:
            for key, record in parse_index(
                process.stdout, needed - records.keys(), mirror
            ):
                records[key] = record
            if process.wait():
                raise ValueError(f"could not decompress {index.name}")
    missing = needed - records.keys()
    if missing:
        raise ValueError(
            f"source version absent from signed indexes for {snapshot}: {sorted(missing)}"
        )
    return records


def upstream(bundle):
    # The Rust compiler source tarball includes cargo, std, clippy and rustfmt.
    for name in build.BUNDLES.get(bundle, ()):
        if bundle == "rust" and name != "rustc":
            continue
        pin = build.SOURCES[name]
        source = pin["source"]
        suffix = ".tar.xz" if source["url"].endswith(".tar.xz") else ".tar.gz"
        path = f"upstream/{name}-{pin['version']}{suffix}"
        yield {
            "package": name,
            "version": pin["version"],
            "files": [dict(source, path=path)],
        }


def group_files(manifests):
    pending = {}
    for manifest in manifests.values():
        for package in manifest["packages"]:
            for item in package["files"]:
                path = item["path"]
                if path in pending and pending[path]["sha256"] != item["sha256"]:
                    raise ValueError(f"conflicting source hashes for {path}")
                pending[path] = item
    return dict(sorted(pending.items()))


def download(item, work):
    path = work / item["path"]
    build.fetch(item, path)
    actual = path.stat().st_size
    if actual != item.get("bytes", actual):
        raise ValueError(f"unexpected source size for {path.name}")
    item["bytes"] = actual
    return path


def write_archives(files, work, stage, prefix, limit=MAX_ARCHIVE):
    # Bound temporary disk to one batch of four source files in addition to
    # the output archives. Input is already compressed and never executed.
    paths = list(files)
    sequence = 0
    with ExitStack() as stack, ThreadPoolExecutor(max_workers=4) as pool:
        archive = None
        for offset in range(0, len(paths), 4):
            batch = paths[offset : offset + 4]
            futures = {name: pool.submit(download, files[name], work) for name in batch}
            for name in batch:
                local = futures[name].result()
                info = tarfile.TarInfo(name)
                info.size = files[name]["bytes"]
                size = len(info.tobuf()) + ((info.size + 511) // 512) * 512
                if size + 20480 >= limit:
                    raise ValueError(
                        f"source file exceeds release archive size: {name}"
                    )
                if archive is None or archive.offset + size + 20480 >= limit:
                    stack.close()
                    sequence += 1
                    target = stage / f"{prefix}-{sequence:03d}.tar"
                    archive = stack.enter_context(tarfile.open(target, mode="w"))
                    print(f"Writing {target.name}", flush=True)
                files[name]["archive"] = target.name
                with local.open("rb") as stream:
                    archive.addfile(info, stream)
                local.unlink()


def publish(selected, source_dir, out, snapshot, work, stage):
    required = {
        name: requirements(source_dir / f"{name}.sources.tsv") for name in selected
    }
    records = resolve(work, snapshot, set().union(*required.values()))
    manifests = {}
    for name, keys in required.items():
        packages = [records[key] for key in sorted(keys)]
        packages.extend(upstream(name))
        manifests[name] = {
            "id": name,
            "debian_snapshot": snapshot,
            "packages": packages,
        }
    files = group_files(manifests)
    prefix = (
        "runfob-sources"
        if set(selected) == set(IDS)
        else f"runfob-{'-'.join(selected)}-sources"
    )
    write_archives(files, work, stage, prefix)
    for name, manifest in manifests.items():
        for package in manifest["packages"]:
            package["files"] = [files[item["path"]] for item in package["files"]]
        build.write_json(stage / f"{name}.sources.json", manifest)
    for path in stage.iterdir():
        path.replace(out / path.name)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--input", type=Path, required=True, help="directory with <id>.sources.tsv"
    )
    parser.add_argument(
        "--out",
        type=Path,
        required=True,
        help="directory for manifests and source tarballs",
    )
    parser.add_argument(
        "--only", default=",".join(IDS), help="subset of " + ",".join(IDS)
    )
    args = parser.parse_args()
    selected = args.only.split(",")
    if len(set(selected)) != len(selected) or not set(selected).issubset(IDS):
        parser.error("--only must list each supported component at most once")
    args.out.mkdir(parents=True, exist_ok=True)
    snapshot = os.environ.get("RUNFOB_SNAPSHOT", build.SNAPSHOT)
    with (
        tempfile.TemporaryDirectory() as work,
        tempfile.TemporaryDirectory(dir=args.out) as stage,
    ):
        publish(selected, args.input, args.out, snapshot, Path(work), Path(stage))


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f"runfob sources: {error}")
