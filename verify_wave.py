#!/usr/bin/env python3
"""Authenticate and reconstruct one Bowfin cybersecurity evidence checkpoint."""

from __future__ import annotations

import argparse
import hashlib
import json
import tempfile
import zipfile
from pathlib import Path


def digest(path: Path) -> str:
    value = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            value.update(chunk)
    return value.hexdigest()


def require_file(root: Path, record: dict[str, object]) -> Path:
    path = root / str(record["path"])
    if not path.is_file():
        raise SystemExit(f"missing file: {path}")
    expected_bytes = int(record["bytes"])
    actual_bytes = path.stat().st_size
    if actual_bytes != expected_bytes:
        raise SystemExit(
            f"size mismatch: {path}: {actual_bytes} != {expected_bytes}"
        )
    expected_hash = str(record["sha256"])
    actual_hash = digest(path)
    if actual_hash != expected_hash:
        raise SystemExit(
            f"SHA-256 mismatch: {path}: {actual_hash} != {expected_hash}"
        )
    return path


def test_zip(path: Path) -> None:
    with zipfile.ZipFile(path) as archive:
        failed = archive.testzip()
    if failed is not None:
        raise SystemExit(f"ZIP integrity failure in {path}: {failed}")


def reconstruct(
    root: Path, artifact: dict[str, object], output_dir: Path
) -> Path:
    output = output_dir / str(artifact["canonical_name"])
    output.parent.mkdir(parents=True, exist_ok=True)
    with output.open("wb") as destination:
        for part in artifact["parts"]:
            part_path = require_file(root, part)
            with part_path.open("rb") as source:
                for chunk in iter(lambda: source.read(1024 * 1024), b""):
                    destination.write(chunk)
    expected_bytes = int(artifact["bytes"])
    actual_bytes = output.stat().st_size
    if actual_bytes != expected_bytes:
        raise SystemExit(
            f"reconstructed size mismatch: {output}: "
            f"{actual_bytes} != {expected_bytes}"
        )
    expected_hash = str(artifact["sha256"])
    actual_hash = digest(output)
    if actual_hash != expected_hash:
        raise SystemExit(
            f"reconstructed SHA-256 mismatch: {output}: "
            f"{actual_hash} != {expected_hash}"
        )
    if artifact.get("zip_test", False):
        test_zip(output)
    return output


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("wave_directory", type=Path)
    parser.add_argument("--output-dir", type=Path)
    args = parser.parse_args()

    root = args.wave_directory.resolve()
    manifest_path = root / "PUBLICATION.json"
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))

    for record in manifest.get("files", []):
        require_file(root, record)

    if args.output_dir is None:
        with tempfile.TemporaryDirectory(prefix="bowfin-evidence-") as temporary:
            outputs = [
                reconstruct(root, artifact, Path(temporary))
                for artifact in manifest["artifacts"]
            ]
            names = [path.name for path in outputs]
    else:
        output_dir = args.output_dir.resolve()
        output_dir.mkdir(parents=True, exist_ok=True)
        outputs = [
            reconstruct(root, artifact, output_dir)
            for artifact in manifest["artifacts"]
        ]
        names = [str(path) for path in outputs]

    print(
        json.dumps(
            {
                "valid": True,
                "checkpoint": manifest["checkpoint"],
                "candidate_commit": manifest["candidate"]["commit"],
                "artifacts": names,
            },
            sort_keys=True,
        )
    )


if __name__ == "__main__":
    main()
