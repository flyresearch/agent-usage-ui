"""Verify an installed macOS or Windows executable against the release catalog."""
import argparse
import json
import subprocess
from decimal import Decimal
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("executable", type=Path)
parser.add_argument("catalog", type=Path)
args = parser.parse_args()
version = json.loads(args.catalog.read_bytes())["version"]
base = "gemini-4-hydrogen"
sample = {"input": 10000, "cache_read": 2000, "output": 3000, "reasoning": 1000}
for model, writes, reference, usd in [
    (base, 0, None, Decimal("0.04515")),
    (base + "-tiered-high", 0, base, Decimal("0.04515")),
    (base + "-tiered-high", 1, base, None),
    (base + "-unlisted", 0, None, None),
]:
    row = {"model": model, "agent": "agy", "source_id": "sample",
           "time_basis": "event_timestamp", "tokens": dict(sample, cache_write=writes)}
    result = subprocess.run([str(args.executable.resolve()), "--price-check"],
                            input=json.dumps(row).encode(), capture_output=True, timeout=20, check=True)
    actual = json.loads(result.stdout, parse_float=Decimal)
    if actual != {"version": version, "reference": reference, "usd": usd}:
        raise SystemExit(f"Installed estimate mismatch for {model}: {actual}")
print(f"{version}: four installed pricing checks passed")
