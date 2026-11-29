#!/usr/bin/env python3
"""Attribute BED-038 Wave 1A and AUTH-005 rejections in metadata-only builds."""

import argparse
import concurrent.futures
import difflib
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import threading

BASELINES = {
    "1a": "0f9acc39d60079bf078141a0a2874c5ce964803d",
    "1b": "481962d24e1548aa964cc168419a8bf14ac77021",
}
AUTH_005_CASE_SHA256 = "56e0eb1dbbcf48736405e12ddc78b67b354e0ecd3fe1028835f6dff7dee42cde"
COMMIT = "051478957371ee0084a7c0913941d2a8c4757bb9"
TARGET = "x86_64-unknown-linux-gnu"
SITES = {
    "execution": "compiler/execution/mod.rs",
    "native": "compiler/execution/native/mod.rs",
    "plan": "compiler/execution/native/plan.rs",
    "trap": "compiler/execution/native/trap_plan.rs",
}
CASE_ID = re.compile(r"(?:API-00[1-6]|SELECT-002)-[a-z]+(?:-[a-z]+)*")
SCANNER_HASH = "efcc3bcb0dac9cf6154ce86f4c042ec815542e3ddbd2d5511845bc6c69594f93"
ALLOWLIST_HASH = "44475da1b95639af50e9b35583a19780d57731da2995ef566afa8f33f5e8bf52"


def digest(data):
    return hashlib.sha256(data).hexdigest()


def write_json(path, value):
    path.write_text(json.dumps(value, indent=2, sort_keys=True) + "\n", encoding="utf-8")


def git(repo, *args):
    return subprocess.check_output(["git", "-C", str(repo), *args])


def run(command, directory, environment, receipt):
    argv = [str(arg) for arg in command]
    write_json(receipt / "command.json", {"argv": argv, "cwd": str(directory), "env": environment})
    with (receipt / "stdout").open("wb") as stdout, (receipt / "stderr").open("wb") as stderr:
        result = subprocess.run(
            argv, cwd=directory, env=environment, stdout=stdout, stderr=stderr,
            check=False, timeout=300,
        )
    (receipt / "exit").write_text(f"{result.returncode}\n", encoding="ascii")
    return result.returncode


def unchanged(repo, inventory, baseline):
    if (
        git(repo, "rev-parse", "HEAD").decode().strip() != baseline
        or git(repo, "ls-files", "--stage", "-z") != inventory
        or git(repo, "diff", "--name-only", "-z")
        or git(repo, "ls-files", "--others", "--exclude-standard", "-z")
    ):
        raise RuntimeError("Checkpoint or stage inventory changed during overlay validation")


def attributed_failure(stderr, overlay, source, span, case):
    diagnostics = [json.loads(line) for line in stderr.read_text(encoding="utf-8").splitlines()]
    errors = [
        item for item in diagnostics
        if item.get("level") == "error" and not (
            item.get("code") is None and not item.get("spans")
            and item.get("message", "").startswith("aborting due to ")
        )
    ]
    if len(errors) != 1:
        raise RuntimeError(f"Expected one attributed diagnostic, got {len(errors)}")
    error = errors[0]
    actual_code = (error.get("code") or {}).get("code")
    if actual_code != case["code"] or not re.search(case["message"], error["message"]):
        raise RuntimeError(f"Unexpected diagnostic {actual_code}: {error['message']}")
    if case.get("detail") and not re.search(case["detail"], error.get("rendered") or "", re.DOTALL):
        raise RuntimeError("Diagnostic does not name the intended trait, owner, or first move")
    primary = [item for item in error["spans"] if item["is_primary"]]
    if len(primary) != 1:
        raise RuntimeError(f"Expected one marked primary span, got {len(primary)}")
    actual = primary[0]
    data = source.read_bytes()
    start, end = actual["byte_start"], actual["byte_end"]
    if (
        (overlay / actual["file_name"]).resolve() != source.resolve()
        or not span[0] <= start < end <= span[1]
        or actual["line_start"] != data[:start].count(b"\n") + 1
        or actual["line_end"] != data[:end].count(b"\n") + 1
        or actual["column_start"] != len(data[:start].rsplit(b"\n", 1)[-1].decode()) + 1
        or actual["column_end"] != len(data[:end].rsplit(b"\n", 1)[-1].decode()) + 1
    ):
        raise RuntimeError(f"Primary span outside its expected source region: {actual}")
    return {"code": actual_code, "message": error["message"], "span": actual, "expected_region": span}


def probe_source(case, mode, original):
    body = case["fail" if mode == "reject" else "pass"]
    before = selected = ""
    if mode == "reject":
        before, separator, rest = body.partition("[[")
        selected, closing, after = rest.partition("]]")
        if not separator or not closing or not selected or "[[" in rest or "]]" in after:
            raise RuntimeError("Each failing probe must identify one source region")
        body = before + selected + after
    prefix, suffix = (b"", b"") if case["site"] == "external" else (
        original + b"\n#[cfg(test)]\nmod wave_one_a_probe {\n", b"\n}\n"
    )
    region = len(prefix) + len(before.encode())
    return prefix + body.encode() + suffix, (region, region + len(selected.encode())), body


def verify_case(case, args, snapshot, inventory, rust_paths, ordinary, environment, stop):
    case_dir = args.receipts / case["id"]
    case_dir.mkdir()
    write_json(case_dir / "expectation.json", case)
    external = case["site"] == "external"
    with tempfile.TemporaryDirectory(prefix=f"{case['id']}.", dir=args.work) as directory:
        overlay = Path(directory) / "source"
        if external:
            overlay.mkdir()
            source = overlay / "client.rs"
            original = b""
        else:
            # The full real crate is used. Each case gets its own private copy.
            shutil.copytree(snapshot, overlay)
            source = overlay / SITES[case["site"]]
            original = source.read_bytes()
            (case_dir / "original.rs.txt").write_bytes(original)
        for mode in ("calibrate", "reject") if "fail" in case else ("calibrate",):
            if stop.is_set():
                return
            receipt = case_dir / mode
            receipt.mkdir()
            source_bytes, span, body = probe_source(case, mode, original)
            source.write_bytes(source_bytes)
            (receipt / "probe.rs.txt").write_text(body, encoding="utf-8")
            (receipt / "compiled-source.rs.txt").write_bytes(source_bytes)
            patch = difflib.diff_bytes(
                difflib.unified_diff, original.splitlines(keepends=True),
                source_bytes.splitlines(keepends=True), fromfile=b"base", tofile=b"overlay",
            )
            (receipt / "overlay.diff").write_bytes(b"".join(patch))
            write_json(receipt / "source.json", {
                "original_sha256": digest(original), "compiled_sha256": digest(source_bytes),
                "probe_sha256": digest(body.encode()), "tree": args.tree,
                "baseline": args.baseline, "toolchain_commit": COMMIT, "target": TARGET,
            })
            scan = receipt / "tc001"
            scan.mkdir()
            scan_paths = [source.name] if external else rust_paths
            command = [sys.executable, "-I", "-B", args.scanner, "--root", overlay,
                       "--allowlist", args.allowlist, *scan_paths]
            if run(command, overlay, environment, scan) != 0:
                raise RuntimeError("TC-001 rejected an overlay; inspect its exact source receipt")
            if stop.is_set():
                return
            output = Path(directory) / f"{mode}.rmeta"
            if external:
                config = ["--crate-type=lib", "--crate-name", "wave_one_a_client",
                          "--extern", f"bowfin_compiler={ordinary}"]
                entry = source
            else:
                # Rust 1.80 emits zero bytes of metadata for a --test driver.
                # A test-configured library checks the same private modules
                # without generating a libtest entry point.
                config = ["--cfg", "test", "--crate-type=rlib", "--crate-name", "bowfin_compiler"]
                entry = overlay / "compiler/lib.rs"
            command = [args.rustc, "--edition=2021", "--target", TARGET, *config,
                       "--emit=metadata", "-o", output, "--error-format=json", entry]
            status = run(command, overlay, environment, receipt)
            if mode == "calibrate":
                if status != 0 or not output.is_file() or output.stat().st_size == 0:
                    raise RuntimeError("Legal calibration did not produce metadata")
                write_json(receipt / "metadata.json", {
                    "bytes": output.stat().st_size, "sha256": digest(output.read_bytes()),
                })
            else:
                if status != 1 or output.exists():
                    raise RuntimeError(f"Expected rejection without metadata; exit {status}")
                failure = attributed_failure(receipt / "stderr", overlay, source, span, case)
                write_json(receipt / "attribution.json", failure)
    unchanged(args.repo, inventory, args.baseline)
    (case_dir / "overlay-discarded.log").write_text(
        f"Overlay discarded. Baseline and staged tree {args.tree} remain intact.\n",
        encoding="utf-8",
    )
    print(f"PASS {case['id']}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("repo", "cases", "work", "receipts", "rustc", "scanner", "allowlist"):
        parser.add_argument(f"--{arg}", type=Path, required=True)
    parser.add_argument("--tree", required=True)
    parser.add_argument("--wave", choices=BASELINES, default="1a")
    parser.add_argument("--jobs", type=int, choices=(1, 2, 3), default=1)
    args = parser.parse_args()
    args.baseline = BASELINES[args.wave]
    for attr in ("repo", "cases", "work", "receipts", "scanner", "allowlist"):
        setattr(args, attr, getattr(args, attr).resolve())
    if (
        not args.rustc.is_absolute() or args.rustc.name != "rustc"
        or not re.fullmatch(r"[0-9a-f]{40}", args.tree)
        or digest(args.scanner.read_bytes()) != SCANNER_HASH
        or digest(args.allowlist.read_bytes()) != ALLOWLIST_HASH
    ):
        parser.error("Exact pinned inputs are required")
    environment = {key: os.environ[key] for key in (
        "PATH", "CARGO_HOME", "TMPDIR", "CARGO_TARGET_DIR", "CARGO_NET_OFFLINE",
    )}
    if args.wave == "1a":
        environment["RUSTUP_HOME"] = os.environ["RUSTUP_HOME"]
    elif "LD_LIBRARY_PATH" in os.environ:
        environment["LD_LIBRARY_PATH"] = os.environ["LD_LIBRARY_PATH"]
    environment.update(CARGO_PKG_VERSION="0.0.1", PYTHONDONTWRITEBYTECODE="1")
    tmp = Path(environment["TMPDIR"]).resolve(strict=True)
    target = Path(environment["CARGO_TARGET_DIR"]).resolve(strict=True)
    if (
        tmp.is_relative_to("/tmp") or target.is_relative_to("/tmp")
        or args.work.is_relative_to(args.repo) or args.receipts.is_relative_to(args.repo)
        or len({item.stat().st_dev for item in (args.work, args.receipts.parent, tmp, target)}) != 1
    ):
        parser.error("Overlay and temporary output must be off /tmp and the checkout")
    args.receipts.mkdir()
    identity = subprocess.check_output([str(args.rustc), "-vV"], env=environment, text=True)
    (args.receipts / "rustc.identity").write_text(identity, encoding="utf-8")
    if (
        not identity.startswith("rustc 1.80.0 (051478957 ")
        or f"\ncommit-hash: {COMMIT}\n" not in identity
        or f"\nhost: {TARGET}\n" not in identity
    ):
        parser.error("Rust 1.80.0 compiler identity does not match")
    inventory = git(args.repo, "ls-files", "--stage", "-z")
    unchanged(args.repo, inventory, args.baseline)
    if git(args.repo, "write-tree").decode().strip() != args.tree:
        parser.error("Candidate tree differs from the stage index")
    (args.receipts / "candidate.inventory.stage.z").write_bytes(inventory)
    case_input = args.cases.read_bytes()
    if args.wave == "1b" and digest(case_input) != AUTH_005_CASE_SHA256:
        parser.error("Wave 1B requires the exact AUTH-005-use-after-close case input")
    cases = json.loads(case_input.decode("utf-8"))
    if args.wave == "1a":
        identifiers = [case["id"] for case in cases]
        if len(set(identifiers)) != len(identifiers) or any(
            not (CASE_ID.fullmatch(case["id"]) or case["id"] == "SELECT-001-profile-typed")
            or case["site"] not in {*SITES, "external"} for case in cases
        ):
            parser.error("Probe list is outside Wave 1A or uses duplicate IDs")
    (args.receipts / "case-input.json").write_bytes(case_input)
    # Exact scanner exclusions are retained for intentionally invalid TC-001
    # fixtures. The selected overlays are compiled only after their own scan.
    rust_paths = [
        item.decode() for item in git(args.repo, "ls-files", "-z", "--", "*.rs").split(b"\0")
        if item and not item.startswith((b"tools/rustc-164250/fixtures/", b"tools/rustc-164250/probes/"))
    ]
    if len(rust_paths) != 276:
        parser.error("Exact Rust source census differs")
    stop = threading.Event()
    with tempfile.TemporaryDirectory(prefix="wave-one-a-base.", dir=args.work) as directory:
        base = Path(directory)
        snapshot = base / "source"
        snapshot.mkdir()
        with (base / "snapshot.tar").open("wb") as destination:
            subprocess.run(["git", "-C", str(args.repo), "archive", args.tree],
                           check=True, stdout=destination)
        with tarfile.open(base / "snapshot.tar") as archive:
            archive.extractall(snapshot, filter="data")
        ordinary = base / "libbowfin_compiler.rmeta"
        dep_info = args.receipts / "ordinary.dep-info"
        receipt = args.receipts / "ordinary"
        receipt.mkdir()
        command = [args.rustc, "--edition=2021", "--target", TARGET, "--crate-type=rlib",
                   "--crate-name", "bowfin_compiler", "--error-format=json",
                   f"--emit=metadata={ordinary},dep-info={dep_info}", snapshot / "compiler/lib.rs"]
        if run(command, snapshot, environment, receipt) != 0 or not ordinary.stat().st_size:
            raise RuntimeError("Ordinary library metadata calibration failed")
        if "trap_plan.rs" in dep_info.read_text(encoding="utf-8"):
            raise RuntimeError("The ordinary build unexpectedly includes the test-only trap module")
        write_json(receipt / "metadata.json", {
            "bytes": ordinary.stat().st_size, "sha256": digest(ordinary.read_bytes()),
        })

        def check(case):
            if stop.is_set():
                return
            try:
                verify_case(case, args, snapshot, inventory, rust_paths, ordinary, environment, stop)
            except Exception as error:
                stop.set()
                raise RuntimeError(f"{case['id']}: {error}") from error

        with concurrent.futures.ThreadPoolExecutor(max_workers=args.jobs) as pool:
            for future in concurrent.futures.as_completed([pool.submit(check, case) for case in cases]):
                future.result()
    unchanged(args.repo, inventory, args.baseline)
    print(f"Completed {len(cases)} independent metadata-only cases on tree {args.tree}.")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as exc:
        sys.exit(str(exc))
