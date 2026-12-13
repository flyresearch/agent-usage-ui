"""Build temporary Ed25519 fixtures, then test both desktop price stores."""

import base64
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import price_release as release
from check_pricing_parity import swift_check
from pricing_audit import ROOT, read

SWIFT = r"""
import Foundation
import UsageCore
let now:Int64=1800000000
func bytes(_ name:String) throws -> Data {try Data(contentsOf:URL(fileURLWithPath:name))}
let channel=try JSONDecoder().decode(PriceChannel.self,from:bytes("channel.json"))
let bundled=try PriceCatalog.decode(bytes("bundled.json"))
func load()->PriceStore {
    PriceStore(root:URL(fileURLWithPath:"swift",isDirectory:true),channel:channel,bundled:bundled,now:now)
}
let store=load()
precondition(store.snapshot(now:now).sequence==0)
for name in ["tamper","duplicate","expired","hash","schema","future"] {
    let data=try bytes(name)
    precondition((try? store.install(data,now:now))==nil,name)
}
try store.install(bytes("one"),now:now)
try store.install(bytes("one"),now:now)
precondition(load().snapshot(now:now).sequence==1)
precondition(store.snapshot(now:now).catalog.rate(for:"gpt-6.3-astra") != nil)
precondition(store.snapshot(now:now+50).catalog.rate(for:"gpt-6.3-astra")==nil)
precondition(store.snapshot(now:now+100).catalog.rates.isEmpty)
try store.install(bytes("two"),now:now)
precondition((try? store.install(bytes("one"),now:now))==nil)
precondition((try? store.install(bytes("tamper"),now:now))==nil)
precondition(load().snapshot(now:now).sequence==2)
try Data("bad".utf8).write(to:URL(fileURLWithPath:"swift/2.aup"))
let recovered=load()
precondition(recovered.snapshot(now:now).sequence==1)
precondition((try? recovered.install(bytes("one"),now:now))==nil)
try recovered.install(bytes("three"),now:now)
precondition(load().snapshot(now:now).sequence==3)
"""


def fixtures(tmp, catalog):
    key = tmp / "temp.pem"
    subprocess.run(
        ["openssl", "genpkey", "-algorithm", "ED25519", "-out", key], check=True
    )
    pub = subprocess.check_output(
        ["openssl", "pkey", "-in", key, "-pubout", "-outform", "DER"]
    )
    channel = read(release.CHANNEL.read_bytes())
    channel["key"] = base64.b64encode(pub[-32:]).decode()
    now = 1800000000
    channel["deadlines"] = {"gpt-6.3-astra": now + 50}
    (tmp / "channel.json").write_text(json.dumps(channel))
    (tmp / "bundled.json").write_bytes(release.BASE.read_bytes())
    for seq, name in enumerate(["one", "two", "three", "expired", "future"], 1):
        issued = (
            now + 500 if name == "future" else now - 110 if name == "expired" else now
        )
        packet = release.sign(catalog, channel, key, seq, issued, 100)
        (tmp / name).write_bytes(packet)
        if seq <= 3:
            release.stage(tmp / "release", seq, packet)
    data = (tmp / "one").read_bytes()
    old, remaining = release.rollback(data, channel, key, now + 20)
    if old != catalog or remaining != 80:
        raise ValueError("rollback changed content or lifetime")
    if (tmp / "release/current.aup").read_bytes() != (tmp / "three").read_bytes():
        raise ValueError("unexpected static channel")
    (tmp / "tamper").write_bytes(bytes([data[0] ^ 1]) + data[1:])
    for name in ["duplicate", "hash", "schema"]:
        header, raw = data[64:].split(b"\n")
        meta = read(header)
        if name == "duplicate":
            raw = b'{"schema_version":1,' + raw[1:]
            meta["sha256"] = release.digest(raw)
        elif name == "hash":
            meta["sha256"] = "0" * 64
        else:
            meta["schema"] = 2
        body = release.canonical(meta) + b"\n" + raw
        (tmp / "body").write_bytes(body)
        sig = subprocess.check_output(
            [
                "openssl",
                "pkeyutl",
                "-sign",
                "-inkey",
                key,
                "-rawin",
                "-in",
                tmp / "body",
            ]
        )
        (tmp / name).write_bytes(sig + body)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as d:
        tmp = Path(d)
        fixtures(tmp, read(Path(sys.argv[1]).read_bytes())["candidate"])
        swift_check(tmp, SWIFT)
        subprocess.run(["./swift-check"], cwd=tmp, check=True)
        subprocess.run(
            [
                "cargo",
                "test",
                "--locked",
                "--lib",
                "signed_price_channel",
                "--",
                "--ignored",
            ],
            cwd=ROOT / "windows-ui/src-tauri",
            env={**os.environ, "PRICE_FIXTURES": d},
            check=True,
        )
