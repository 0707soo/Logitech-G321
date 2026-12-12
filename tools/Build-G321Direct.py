"""Assemble a local x64 G321 direct-APO candidate; does not install or publish."""
from __future__ import annotations

import argparse
import hashlib
import re
import struct
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BINARIES = ("g321-control-gui.exe", "g321-control.exe", "g321_apo.dll")
PRESETS = ("Default", "Presence + Treble", "Bass Boost", "Talking", "Gaming")
SCRIPTS = ("Setup-G321Direct.cmd", "Setup-G321Direct.ps1", "AppDeployment.ps1")


def read_file(path: Path) -> bytes:
    if path.is_symlink() or not path.is_file():
        raise ValueError(f"Not a regular input file: {path}")
    data = path.read_bytes()
    if not data:
        raise ValueError(f"Empty input: {path}")
    return data


def is_pe_x64(data: bytes, dll: bool) -> bool:
    if len(data) < 64 or data[:2] != b"MZ":
        return False
    offset = struct.unpack_from("<I", data, 60)[0]
    if offset < 64 or offset + 26 > len(data):
        return False
    if data[offset : offset + 4] != b"PE\0\0":
        return False
    machine = struct.unpack_from("<H", data, offset + 4)[0]
    flags, magic = struct.unpack_from("<HH", data, offset + 22)
    return machine == 0x8664 and magic == 0x20B and bool(flags & 0x2000) == dll


def has_direct_build_marker(data: bytes) -> bool:
    # Check the actual PE export table without loading the candidate DLL.
    try:
        pe = struct.unpack_from("<I", data, 60)[0]
        section_count = struct.unpack_from("<H", data, pe + 6)[0]
        opt_len = struct.unpack_from("<H", data, pe + 20)[0]
        optional = pe + 24
        if opt_len < 120 or not 1 <= section_count <= 96:
            return False
        export_rva, export_len = struct.unpack_from("<II", data, optional + 112)
        if not export_rva or export_len < 40:
            return False

        def offset(rva: int, length: int) -> int:
            for index in range(section_count):
                section = optional + opt_len + index * 40
                address, raw_length, raw = struct.unpack_from("<III", data, section + 12)
                diff = rva - address
                if 0 <= diff and diff + length <= raw_length and raw + diff + length <= len(data):
                    return raw + diff
            raise ValueError("Unmapped export address")

        directory = offset(export_rva, 40)
        names = struct.unpack_from("<I", data, directory + 24)[0]
        table = struct.unpack_from("<I", data, directory + 32)[0]
        if not 1 <= names <= 4096:
            return False
        start = offset(table, names * 4)
        marker = b"G321DirectRegistrationBuild\0"
        for (rva,) in struct.iter_unpack("<I", data[start : start + names * 4]):
            try:
                pos = offset(rva, len(marker))
            except ValueError:
                continue
            if data[pos : pos + len(marker)] == marker:
                return True
        return False
    except (struct.error, ValueError):
        return False


def digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def make_package(binaries: Path, notices: Path, output: Path, source: str) -> None:
    if not re.fullmatch(r"[0-9a-f]{40}(?:-local)?", source):
        raise ValueError("Use a Git commit hash, with -local only for an uncommitted test build.")
    items = {name: read_file(ROOT / "package" / name) for name in SCRIPTS}
    for name in BINARIES:
        data = read_file(binaries / name)
        if not is_pe_x64(data, name.endswith(".dll")):
            raise ValueError(f"Unexpected Windows x64 PE type: {name}")
        if name.endswith(".dll") and not has_direct_build_marker(data):
            raise ValueError("Rebuild g321-apo with the direct-registration feature.")
        items[name] = data
    items["THIRD-PARTY-NOTICES.txt"] = read_file(notices)
    for name in [*(f"{p}.json" for p in PRESETS), "SOURCES.md"]:
        items[f"preset/{name}"] = read_file(ROOT / "preset" / name)
    items["README.md"] = read_file(ROOT / "package" / "DIRECT-DEPLOYMENT.md")
    items["BUILD-INFO.txt"] = (
        f"G321 Control direct APO\nSource: {source}\n"
        "No bundled external driver or signed PnP package.\n"
    ).encode("ascii")
    items["SHA256SUMS.txt"] = "".join(
        f"{digest(data)}  {name}\n" for name, data in sorted(items.items())
    ).encode("ascii")
    with zipfile.ZipFile(output, "x", zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
        for name, data in sorted(items.items()):
            archive.writestr(zipfile.ZipInfo(name), data, compress_type=zipfile.ZIP_DEFLATED)
    with zipfile.ZipFile(output) as archive:
        if archive.testzip() is not None or archive.namelist() != sorted(items):
            raise ValueError("The candidate archive failed verification.")
        for name, data in items.items():
            if digest(archive.read(name)) != digest(data):
                raise ValueError(f"Archive member changed: {name}")
    print(f"{digest(output.read_bytes())}  {output.name}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binaries", type=Path, required=True)
    parser.add_argument("--notices", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--source", required=True)
    args = parser.parse_args()
    make_package(args.binaries, args.notices, args.output, args.source)
