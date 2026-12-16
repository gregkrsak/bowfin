#!/usr/bin/env python3
"""N1 native-object inspection. A pass is not a final-executable qualification.

Run only inside the authenticated N1-TL1 environment before native entry.
Raw binutils output is retained alongside the JSON result. Final-executable
imports, selected CRT relocations, provider resolution, and rooted final calls
remain separate mandatory gates.
"""
import argparse
import hashlib
import importlib.util
import json
import pathlib
import re
import subprocess
import sys

ROOTS = ("compute", "trap", "short", "wide_trap")
ROUTES = ("llvm", "c")
READELF = "/usr/bin/x86_64-linux-gnu-readelf"
OBJDUMP = "/usr/bin/x86_64-linux-gnu-objdump"
_ENTRY_SPEC = importlib.util.spec_from_file_location(
    "n1_inspection_entry_bytes", pathlib.Path(__file__).resolve().with_name("prove-entry-bytes.py"))
ENTRY = importlib.util.module_from_spec(_ENTRY_SPEC)
_ENTRY_SPEC.loader.exec_module(ENTRY)


class CaptureIncomplete(ValueError):
    """Tool inspection was not run because its custody gate is incomplete."""


def capture(argv, path):
    # Piped subprocess.run collects unbounded output in memory and its direct
    # child timeout does not establish descendant settlement. The separate
    # bounded transport is still non-authorizing and not yet integrated with
    # authenticated tool/input custody. Never launch a tool from this path
    # until both bounded transport and owned-process settlement are proved.
    raise CaptureIncomplete("bounded inspection capture and process settlement unavailable")



def call_graph(disassembly, defined, allowed_external):
    """Reject unresolved/indirect transfers, retaining inter-function edges.

    The complete generated-responsibility review is an additional gate: an
    allowed direct target here is not evidence that it performs valid work.
    """
    lines = disassembly.splitlines()
    function = None
    edges = []
    for index, line in enumerate(lines):
        heading = re.fullmatch(r"[0-9a-fA-F]+ <([^>]+)>:", line.strip())
        if heading:
            function = heading.group(1)
            continue
        transfer = re.search(r"\b(callq?|j[a-z]+|loop(?:e|ne|z|nz)?)\s+([^\s,]+)", line)
        if transfer and transfer.group(2).startswith('*'):
            raise ValueError("indirect call or jump")
        if re.search(r"\b(?:syscall|sysenter|int)\b", line):
            raise ValueError("direct system instruction")
        if not transfer:
            continue
        if function not in defined:
            raise ValueError("control transfer outside a recognized function")
        # A relocation printed on the next line belongs to this instruction
        # only when that entire line is a relocation row. Do not accidentally
        # attribute a relocation belonging to the next instruction.
        next_line = lines[index + 1] if index + 1 < len(lines) else ''
        relocation_row = next_line if re.match(r'^\s*[0-9a-fA-F]+:\s+R_X86_64_', next_line) else ''
        nearby = line + ' ' + relocation_row
        reloc = re.search(r"R_X86_64_(?:PLT32|PC32)\s+([^\s+\-]+)", nearby)
        if reloc:
            target = reloc.group(1)
        else:
            address = re.search(r"\b(?:callq?|j[a-z]+|loop(?:e|ne|z|nz)?)\s+[0-9a-fA-F]+\s+<([^>]+)>", line)
            if not address:
                raise ValueError("unresolved direct control transfer")
            target = address.group(1)
            # objdump renders a local branch destination inside its containing
            # function as function+offset, not as another function identity.
            if target.startswith(function + '+0x'):
                if not re.fullmatch(re.escape(function) + r'\+0x[0-9a-fA-F]+', target):
                    raise ValueError('malformed local branch destination')
                target = function
        if target not in defined and target not in allowed_external:
            raise ValueError("unexpected direct control target: " + target)
        if transfer.group(1).startswith('call') or target != function:
            edges.append([function, target])
    return edges


def inspect_text(root, route, header, sections, symbols, relocs, disassembly):
    """Parse already-retained tool output without invoking any host tools."""
    if root not in ROOTS or route not in ROUTES:
        raise ValueError("unknown N1 object")
    name = root + "." + route
    for pattern in (r"Class:\s+ELF64\b", r"Data:\s+2's complement, little endian",
                    r"Type:\s+REL\b", r"Machine:\s+Advanced Micro Devices X86-64"):
        if not re.search(pattern, header):
            raise ValueError(name + ": wrong ELF identity")
    if re.search(r"\.(?:preinit_array|init_array|fini_array|ctors|dtors|tdata|tbss)(?:\s|\.)", sections):
        raise ValueError(name + ": forbidden constructor or TLS section")
    if re.search(r"\b(?:TLS|IFUNC)\b", symbols) or re.search(r"R_X86_64_(?:TLS|DTP|TP|GOTTPOFF|TPOFF)", relocs):
        raise ValueError(name + ": forbidden TLS or IFUNC")
    if re.search(r"\b(?:R_X86_64_.*TLS.*|R_X86_64_.*TPOFF.*|R_X86_64_.*DTP.*)\b", relocs):
        raise ValueError(name + ": forbidden TLS relocation")
    undef = set()
    defined_functions = set()
    for line in symbols.splitlines():
        fields = line.split()
        if len(fields) < 8 or not re.fullmatch(r"\d+:", fields[0]):
            continue
        kind, ndx, symbol = fields[3], fields[6], fields[7]
        if ndx == "UND" and symbol:
            undef.add(symbol)
        if kind == "FUNC" and ndx not in ("UND", "ABS"):
            defined_functions.add(symbol)
    allowed = set() if route == "llvm" else {"__stack_chk_fail"}
    if not undef.issubset(allowed):
        raise ValueError(name + ": unexpected undefined symbols " + repr(sorted(undef - allowed)))
    expected = "b38_n1_" + route + "_" + root
    if expected not in defined_functions:
        raise ValueError(name + ": expected native entry missing")
    if re.search(r"(?:machine|interpreter|dispatch|dlsym|dlopen)", symbols, re.I):
        raise ValueError(name + ": prohibited symbol")
    # Inspect every function, not merely an incompletely recovered rooted set.
    edges = call_graph(disassembly, defined_functions, allowed)
    if re.search(r"\b(?:RPATH|RUNPATH)\b", sections + relocs):
        raise ValueError(name + ": prohibited search path")
    return {"entry": expected, "undefined": sorted(undef),
            "functions": sorted(defined_functions), "direct_call_edges": edges,
            "status": "object-checks-only"}


def inspect_one(directory, logs, root, route):
    path = directory / (root + "." + route + ".o")
    name = root + "." + route
    if path.is_symlink() or not path.is_file():
        raise ValueError(name + ": object is not a regular file")
    # This only bounds and checks the file read. The subsequent tool commands
    # still require separately established immutable input and process custody.
    obj = ENTRY.file_bytes(path)
    header = capture([READELF, "-hW", str(path)], logs / (name + ".header"))
    sections = capture([READELF, "-SW", str(path)], logs / (name + ".sections"))
    symbols = capture([READELF, "-sW", str(path)], logs / (name + ".symbols"))
    relocs = capture([READELF, "-rW", str(path)], logs / (name + ".relocations"))
    disassembly = capture([OBJDUMP, "-drw", str(path)], logs / (name + ".disassembly"))
    result = inspect_text(root, route, header, sections, symbols, relocs, disassembly)
    result.update({"object": str(path), "bytes": len(obj), "sha256": hashlib.sha256(obj).hexdigest()})
    return result


def main():
    p = argparse.ArgumentParser()
    p.add_argument("object_directory", type=pathlib.Path)
    p.add_argument("evidence_directory", type=pathlib.Path)
    args = p.parse_args()
    args.evidence_directory.mkdir(mode=0o700, parents=False, exist_ok=False)
    results = []
    try:
        for root in ROOTS:
            for route in ROUTES:
                results.append(inspect_one(args.object_directory, args.evidence_directory, root, route))
        result = {"status": "OBJECT_CHECKS_ONLY", "objects": results,
                  "final_executable_gate": "NOT_PERFORMED"}
        # A partial object inspection cannot by itself authorize entry.
        code = 1
    except CaptureIncomplete as exc:
        result = {"status": "INCOMPLETE", "objects": results, "reason": str(exc),
                  "final_executable_gate": "NOT_PERFORMED"}
        code = 1
    except (OSError, UnicodeError, ValueError, subprocess.SubprocessError) as exc:
        result = {"status": "REJECTED", "objects": results, "reason": str(exc),
                  "final_executable_gate": "NOT_PERFORMED"}
        code = 1
    (args.evidence_directory / "object-summary.json").write_text(
        json.dumps(result, sort_keys=True, indent=2) + "\n", encoding="utf-8")
    return code


if __name__ == "__main__":
    sys.exit(main())
