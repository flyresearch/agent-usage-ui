"""Exercise the actual Swift and Windows Rust pricing modules on synthetic data."""

from copy import deepcopy
import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import pricing_audit as audit

SWIFT = """
import Foundation
import UsageCore
let decoder = JSONDecoder()
let rows = try decoder.decode([UsageRow].self, from: Data(contentsOf: URL(fileURLWithPath:"rows.json")))
for path in CommandLine.arguments.dropFirst() {
    let bytes = try Data(contentsOf: URL(fileURLWithPath:path))
    guard let catalog = try? PriceCatalog.decode(bytes) else { print("invalid"); continue }
    for row in rows {
        if let value = try catalog.estimate(row) {
            print(NSDecimalNumber(decimal:value * 1_000_000_000_000_000).stringValue)
        } else { print("missing") }
    }
}
"""
RUST = """
#![allow(dead_code)]
mod model;
mod pricing;
fn main() {
    let rows: Vec<model::UsageRow> = serde_json::from_slice(&std::fs::read("rows.json").unwrap()).unwrap();
    for path in std::env::args().skip(1) {
        let text = std::fs::read_to_string(path).unwrap();
        let Ok(catalog) = pricing::PriceCatalog::decode(&text) else { println!("invalid"); continue };
        for row in &rows {
            match catalog.estimate_row_scaled(row).unwrap() {
                Some(v) => println!("{v}"),
                None => println!("missing"),
            }
        }
    }
}
"""


def swift_check(tmp, source):
    def run(*args):
        return subprocess.check_output(args, cwd=tmp, text=True).strip()

    swift = audit.ROOT / "offline-ui"
    run("swift", "build", "--package-path", swift, "--target", "UsageCore")
    build = Path(run("swift", "build", "--package-path", swift, "--show-bin-path"))
    (tmp / "main.swift").write_text(source)
    run(
        "swiftc",
        "-I",
        build if (build / "UsageCore.o").exists() else build / "Modules",
        *(
            [build / "UsageCore.o"]
            if (build / "UsageCore.o").exists()
            else (build / "UsageCore.build").glob("*.swift.o")
        ),
        "main.swift",
        "-o",
        "swift-check",
    )


def check(tmp, catalog):
    def run(*args):
        return subprocess.check_output(args, cwd=tmp, text=True).strip()

    swift_check(tmp, SWIFT)
    rust = audit.ROOT / "windows-ui/src-tauri"
    (tmp / "src").mkdir()
    # Resolve include_str! relative to the production source directory.
    (tmp / "src/main.rs").write_text(
        RUST.replace("mod model;", f'#[path="{rust}/src/model.rs"] mod model;').replace(
            "mod pricing;", f'#[path="{rust}/src/pricing.rs"] mod pricing;'
        )
    )
    deps = [
        line
        for line in (rust / "Cargo.toml").read_text().splitlines()
        if line.startswith(("chrono =", "serde =", "serde_json ="))
    ]
    (tmp / "Cargo.toml").write_text(
        '[package]\nname="audit"\nversion="0.1.0"\nedition="2021"\n[dependencies]\n'
        + "\n".join(deps)
    )
    (tmp / "Cargo.lock").write_bytes((rust / "Cargo.lock").read_bytes())
    run("cargo", "build", "--offline", "--quiet")

    rows = []
    for m in [*catalog["rates"], *catalog["references"], "unknown"]:
        for bucket in [*audit.FIELDS, None]:
            rows.append(
                dict(
                    agent="codex",
                    source_id="fixture",
                    model=m,
                    time_basis="event",
                    tokens={f: int(f == bucket) for f in audit.FIELDS},
                )
            )
    (tmp / "rows.json").write_text(json.dumps(rows))
    invalid = deepcopy(catalog)
    invalid["references"] = {"a": "b", "b": "a"}
    cases = [catalog, invalid, dict(catalog, currency="EUR")]
    paths = []
    for i, c in enumerate(cases):
        paths.append(f"case{i}.json")
        (tmp / paths[-1]).write_text(json.dumps(c))
    expected = []
    for row in rows:
        _, amount = audit.estimate(catalog, row)
        expected.append("missing" if amount is None else str(int(amount * 10**15)))
    expected.extend(["invalid", "invalid"])
    for executable in ("./swift-check", "./target/debug/audit"):
        actual = run(executable, *paths).splitlines()
        if actual != expected:
            raise ValueError(f"pricing mismatch in {executable}")
    return dict(rows=len(rows), rejections=2, matched=True)


if __name__ == "__main__":
    with TemporaryDirectory() as folder:
        print(
            json.dumps(
                check(
                    Path(folder), json.loads(Path(sys.argv[1]).read_text())["candidate"]
                )
            )
        )
