"""Build a reviewed, signed static price channel. No outbound network or Git writes."""

import argparse
import base64
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

from pricing_audit import (
    BASE,
    CHANNEL,
    URLS,
    audit_version,
    digest,
    read,
    require,
    reconcile,
)
from datetime import datetime, timezone

MAX = 512 * 1024


def canonical(obj):
    data = json.dumps(
        obj, sort_keys=True, separators=(",", ":"), ensure_ascii=False
    ).encode()
    require(data.isascii())
    return data


def sign(catalog, channel, key, sequence, now, lifetime):
    require(0 < sequence < 2**63 and 0 < lifetime <= 45 * 86400)
    public = subprocess.check_output(
        ["openssl", "pkey", "-in", key, "-pubout", "-outform", "DER"]
    )
    require(
        public
        == bytes.fromhex("302a300506032b6570032100")
        + base64.b64decode(channel["key"], validate=True)
    )
    raw = canonical(catalog)
    meta = dict(
        schema=1,
        version=catalog["version"],
        sequence=sequence,
        issued=now,
        expires=now + lifetime,
        sha256=digest(raw),
        deadlines=channel["deadlines"],
    )
    body = canonical(meta) + b"\n" + raw
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "body"
        path.write_bytes(body)
        signature = subprocess.check_output(
            ["openssl", "pkeyutl", "-sign", "-inkey", key, "-rawin", "-in", path]
        )
    require(len(signature) == 64 and len(body) + 64 <= MAX)
    return signature + body


def stage(folder, sequence, packet):
    folder.mkdir(parents=True, exist_ok=True)
    current = folder / "current.aup"
    versions = folder / "versions"
    versions.mkdir(exist_ok=True)
    if current.exists():
        old = read(current.read_bytes()[64:].split(b"\n", 1)[0])
        require(sequence > old["sequence"])
    target = versions / f"{sequence}.aup"
    # A retry can finish an interrupted promotion, but never rewrite a version.
    if target.exists():
        require(target.read_bytes() == packet)
    else:
        with target.open("xb") as f:
            f.write(packet)
            f.flush()
            os.fsync(f.fileno())
    with tempfile.NamedTemporaryFile(dir=folder, delete=False) as f:
        f.write(packet)
        f.flush()
        os.fsync(f.fileno())
    os.replace(f.name, current)


def rollback(raw, channel, key, now):
    """Reissue only an authentic edition. Never extend its validity or drop deadlines."""
    header, data = raw[64:].split(b"\n", 1)
    meta = read(header)
    catalog = read(data)
    require(meta["issued"] <= now < meta["expires"])
    original = dict(channel, deadlines=meta["deadlines"])
    require(
        raw
        == sign(
            catalog,
            original,
            key,
            meta["sequence"],
            meta["issued"],
            meta["expires"] - meta["issued"],
        )
    )
    for name, deadline in meta["deadlines"].items():
        channel["deadlines"][name] = min(
            deadline, channel["deadlines"].get(name, deadline)
        )
    return catalog, meta["expires"] - now


def reviewed(raw, captures, now):
    report = read(raw)
    require(report["baseline_sha256"] == digest(BASE.read_bytes()))
    require(report == reconcile(captures, report["as_of"]))
    require(set(report["sources"]) == set(URLS))
    require(all("error" not in s for s in report["sources"].values()))
    catalog = report["candidate"]
    require(catalog["version"] == audit_version(catalog))
    require(not set(report["changes"]).intersection(report["field_conflicts"]))
    require(
        report["as_of"] == datetime.fromtimestamp(now, timezone.utc).date().isoformat()
    )
    for source in report["sources"].values():
        require(
            -300 <= now - datetime.fromisoformat(source["at"]).timestamp() <= 48 * 3600
        )
    return catalog, 30 * 86400


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("report", type=Path)
    p.add_argument("folder", type=Path)
    mode = p.add_mutually_exclusive_group(required=True)
    mode.add_argument("--captures", type=Path)
    mode.add_argument(
        "--rollback", action="store_true", help="input is a previously signed edition"
    )
    p.add_argument("--sequence", required=True, type=int)
    p.add_argument("--key", required=True, type=Path)
    p.add_argument("--reviewed-sha256", required=True)
    args = p.parse_args()
    raw = args.report.read_bytes()
    require(digest(raw) == args.reviewed_sha256)
    require(not args.key.resolve().is_relative_to(args.folder.resolve()))
    now = int(time.time())
    require(args.key.stat().st_mode & 0o077 == 0)
    channel = read(CHANNEL.read_bytes())
    if args.rollback:
        catalog, lifetime = rollback(raw, channel, args.key, now)
    else:
        catalog, lifetime = reviewed(raw, args.captures, now)
    # Gate actual Swift and Rust decoding on the exact in-memory candidate.
    from check_pricing_parity import check

    with tempfile.TemporaryDirectory() as tmp:
        check(Path(tmp), catalog)
    packet = sign(catalog, channel, args.key, args.sequence, now, lifetime)
    stage(args.folder, args.sequence, packet)
    print(
        json.dumps(
            dict(
                version=catalog["version"],
                sequence=args.sequence,
                sha256=digest(packet),
            )
        )
    )


if __name__ == "__main__":
    main()
