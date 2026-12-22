"""Emit the same metadata schema as the worker and toolkit images."""

import hashlib
import json
from pathlib import Path
import sys


def emit(directory: Path, version: str) -> None:
    for component, filename in (("efi", "efi.img"), ("host", "host.squashfs")):
        image = directory / filename
        h = hashlib.sha256()
        with image.open("rb") as stream:
            for block in iter(lambda: stream.read(1024 * 1024), b""):
                h.update(block)
        metadata = {
            "id": component,
            "version": version,
            "bytes": image.stat().st_size,
            "filename": filename,
            "sha256": h.hexdigest(),
            "label": "",
        }
        (directory / f"{component}.json").write_text(json.dumps(metadata, sort_keys=True) + "\n")


if __name__ == "__main__":
    emit(Path(sys.argv[1]), sys.argv[2])
