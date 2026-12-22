"""Read-only public price reconciliation and optional offline fleet impact analysis."""

import argparse
from collections import Counter
from datetime import date, datetime, timezone
from decimal import Decimal, getcontext
from hashlib import sha256
import html
import json
from pathlib import Path
import re
import sqlite3
import sys
from urllib.request import Request, urlopen

getcontext().prec = 60
ROOT = Path(__file__).resolve().parents[1]
BASE = ROOT / "offline-ui/Sources/UsageCore/Resources/prices-v1.json"
URLS = {
    "models": "https://models.dev/api.json",
    "router": "https://openrouter.ai/api/v1/models",
    "openai": "https://developers.openai.com/api/docs/pricing",
    "claude": "https://platform.claude.com/docs/en/about-claude/pricing",
    "google": "https://ai.google.dev/gemini-api/docs/pricing",
    "deepseek": "https://api-docs.deepseek.com/quick_start/pricing/",
}
FIELDS = ("input", "cache_read", "cache_write", "output", "reasoning")
PREFIX = {
    "openai": "gpt-",
    "anthropic": "claude-",
    "google": "gemini-",
    "deepseek": "deepseek-",
    "alibaba": "qwen",
}
LABEL = r"[a-zA-Z0-9._-]{1,64}"
# Known model IDs for table validation and reviewed pricing conventions.
REVIEW = {
    "openai": ("gpt-6.3-astra", "gpt-6.2-sol", "gpt-6.1-terra", "gpt-6-luna"),
    "claude": ("claude-fable-5-2", "claude-opus-5-5", "claude-sonnet-5-5"),
    "google": (
        "gemini-4-carbon",
        "gemini-4-neon",
        "gemini-helium",
        "gemini-4-hydrogen",
    ),
    "deepseek": (
        "deepseek-flash",
        "deepseek-v4-pro",
    ),
}
CHANNEL = BASE.with_name("price-channel.json")


def require(ok):
    if not ok:
        raise ValueError("unexpected data")


def unique(items):
    out = {}
    for k, v in items:
        require(k not in out)
        out[k] = v
    return out


def read(raw):
    return json.loads(raw, object_pairs_hook=unique, parse_float=Decimal)


def digest(raw):
    return sha256(raw).hexdigest()


def fetch(folder):
    folder.mkdir(mode=0o700)
    manifest = {}
    for key, url in URLS.items():
        entry = manifest[key] = {
            "url": url,
            "at": datetime.now(timezone.utc).isoformat(),
        }
        try:
            headers = {
                "User-Agent": "AgentUsage-PricingAudit/1.0",
                "Accept": "text/markdown" if key == "google" else "*/*",
            }
            with urlopen(Request(url, headers=headers), timeout=30) as response:
                require(response.status == 200 and response.url.startswith("https://"))
                data = response.read(16 * 1024 * 1024 + 1)
            require(0 < len(data) <= 16 * 1024 * 1024)
            (folder / key).write_bytes(data)
            entry["sha256"] = digest(data)
        except (OSError, ValueError) as exc:
            entry["error"] = type(exc).__name__
    (folder / "manifest.json").write_text(json.dumps(manifest, indent=2))
    return manifest


def price(value, scale=1):
    if value is None:
        return None
    require(
        re.fullmatch(
            r"[0-9]{1,12}(?:\.[0-9]{1,24})?(?:[eE][+-]?[0-9]{1,2})?", str(value)
        )
    )
    n = Decimal(value) * scale
    require(n <= 1_000_000 and n == n.quantize(Decimal("0.000000001")))
    return format(n.normalize(), "f")


def aggregate(key, data):
    if key == "models":
        rows = (
            (provider, m, r.get("cost", {}))
            for provider in PREFIX
            for m, r in data[provider]["models"].items()
        )
        keys = FIELDS
    else:
        rows = (
            (*r["id"].split("/", 1), r["pricing"])
            for r in data["data"]
            if "/" in r["id"]
        )
        keys = (
            "prompt",
            "input_cache_read",
            "input_cache_write",
            "completion",
            "internal_reasoning",
        )
    out = {}
    for provider, m, cost in rows:
        if key == "router" and provider == "qwen":
            provider = "alibaba"
        if (
            provider not in PREFIX
            or not m.startswith(PREFIX[provider])
            or not re.fullmatch(LABEL, m)
        ):
            continue
        require(m not in out)
        out[m] = {}
        for field, source_field in zip(FIELDS, keys):
            try:
                out[m][field] = price(
                    cost.get(source_field), 1 if key == "models" else 1_000_000
                )
            except (ValueError, ArithmeticError):
                out[m][field] = None
                out[m].setdefault("invalid_fields", []).append(field)
    require(out)
    return out


def _row_cells(row_html):
    return [
        " ".join(html.unescape(re.sub("<[^>]*>", " ", c)).split())
        for c in re.findall(r"<t[hd]\b[^>]*>(.*?)</t[hd]>", row_html, re.S)
    ]


def _first_usd(cell):
    match = re.match(r"^\$([0-9]+(?:\.[0-9]+)?)\b", cell.strip())
    return "$" + match.group(1) if match else None


def _parse_google_standard_table(section):
    match = re.search(r"\nStandard\s*\n\s*<table\b[^>]*>(.*?)</table>", section, re.S)
    if not match:
        return None
    rows_html = re.findall(r"<tr\b[^>]*>(.*?)</tr>", match.group(1), re.S)
    table_rows = [_row_cells(r) for r in rows_html]
    if not table_rows or table_rows[0][:3] != [
        "Feature",
        "Free Tier",
        "Paid Tier, per 1M tokens in USD",
    ]:
        return None
    by_feature = unique((r[0], r[2]) for r in table_rows[1:] if len(r) >= 3)
    usd = r"\$\d+(?:\.\d+)?"
    allowed = {
        "Input price": usd + r"(?: \(text / image / video / audio\))?",
        "Output price (including thinking tokens)": usd,
        "Context caching price": usd + (
            r"(?: Implicit caching only(?: \(explicit caching is not supported\))?\.?"
            r"| " + usd + r" / 1,000,000 tokens per hour \(storage price\))?"
        ),
    }
    if any(not re.fullmatch(pattern, by_feature.get(k, "")) for k, pattern in allowed.items()):
        return None
    inp = _first_usd(by_feature.get("Input price", ""))
    out = _first_usd(by_feature.get("Output price (including thinking tokens)", ""))
    cache_read = _first_usd(by_feature.get("Context caching price", ""))
    if inp is None or out is None or cache_read is None:
        return None
    return (inp, cache_read, None, out)


def official(key, text):
    # Fail closed on header, tier, column or row changes. No fuzzy model mapping.
    rows = []
    if key == "google":
        headings = list(re.finditer(r"^##\s+.+?\{#([a-zA-Z0-9._-]+)\}\s*$", text, re.M))
        sections = {}
        for idx, m in enumerate(headings):
            model_id = m.group(1)
            end = headings[idx + 1].start() if idx + 1 < len(headings) else len(text)
            if model_id.startswith("gemini-"):
                require(model_id not in sections)
                sections[model_id] = text[m.end() : end]
        required = set(REVIEW[key])
        require(required <= sections.keys())
        for model_id, section in sections.items():
            parsed = _parse_google_standard_table(section)
            if parsed is None:
                require(model_id not in required)
                continue
            rows.append((model_id, *parsed))
    elif key == "deepseek":
        table = text.split("<table", 1)[1].split("</table>", 1)[0]
        table_rows = [
            _row_cells(r) for r in re.findall(r"<tr\b[^>]*>(.*?)</tr>", table, re.S)
        ]
        require(bool(table_rows) and table_rows[0][0] == "MODEL" and len(table_rows[0]) >= 2)
        models = [re.sub(r"\s*\(\d+\)$", "", c).strip() for c in table_rows[0][1:]]
        require(all(re.fullmatch(LABEL, m) for m in models))
        peak = {}
        current_metric = None
        for r in table_rows[1:]:
            for label in (
                "1M INPUT TOKENS (CACHE HIT)",
                "1M INPUT TOKENS (CACHE MISS)",
                "1M OUTPUT TOKENS",
            ):
                if label in r:
                    current_metric = label
            if current_metric and "PEAK" in r:
                idx = r.index("PEAK")
                values = r[idx + 1 :]
                require(len(values) == len(models))
                peak[current_metric] = values
                current_metric = None
        require(
            set(peak)
            == {
                "1M INPUT TOKENS (CACHE HIT)",
                "1M INPUT TOKENS (CACHE MISS)",
                "1M OUTPUT TOKENS",
            }
        )
        for col, m in enumerate(models):
            rows.append(
                (
                    m,
                    peak["1M INPUT TOKENS (CACHE MISS)"][col],
                    peak["1M INPUT TOKENS (CACHE HIT)"][col],
                    None,
                    peak["1M OUTPUT TOKENS"][col],
                )
            )
    else:
        if key == "openai":
            blocks = html.unescape(text).split(
                'component-export="TextTokenPricingTables"'
            )
            tables = [
                b.split("</astro-island>")[0]
                for b in blocks[1:]
                if '"tier":[0,"standard"]' in b.split("<table")[0]
            ]
            require(len(tables) == 1)
            text = tables[0]
        else:
            text = text.split('id="model-pricing">')[1]
        table = text.split("<table", 1)[1].split("</table>", 1)[0]
        lines = [
            " ".join(html.unescape(re.sub("<[^>]*>", " ", s)).split())
            for s in re.findall(r"<tr\b[^>]*>(.*?)</tr>", table, re.S)
        ]
        if key == "openai":
            require(
                lines[:2]
                == [
                    "Prompt caching",
                    "Model Input Output Cached input 30m write 12h write",
                ]
            )
            row_re = re.compile(
                rf"^({LABEL})\s+"
                r"Short (\$[0-9.]+) Long \$[0-9.]+\s+"
                r"Short (\$[0-9.]+) Long \$[0-9.]+\s+"
                r"Short (\$[0-9.]+) Long \$[0-9.]+\s+"
                r"Short (\$[0-9.]+) Long \$[0-9.]+\s+"
                r"Short \$[0-9.]+ Long \$[0-9.]+$"
            )
            for line in lines[2:]:
                match = row_re.fullmatch(line)
                require(match is not None)
                m, i, o, r, w = match.groups()
                rows.append((m, i, r, w, o))
        else:
            require(
                lines[:2]
                == [
                    "Model Base tokens Prompt caching",
                    "Name Input Output 5m writes 1h writes Hits and refreshes",
                ]
            )
            for row in re.findall(r"<tr\b[^>]*>(.*?)</tr>", table, re.S)[2:]:
                cells = _row_cells(row)
                if len(cells) != 6:
                    continue
                # Match the label separately from any marketing copy in the cell.
                link = re.search(r"<a\b[^>]*>([^<]+)</a>", row)
                label = link[1].strip() if link else cells[0]
                match = re.fullmatch(r"Claude (Opus|Sonnet|Haiku|Fable) (\d+)\.(\d+)", label)
                if not match:
                    continue
                model = "claude-" + "-".join(match.groups()).lower()
                prices = [re.fullmatch(r"(\$\d+(?:\.\d+)?) / MTok", c) for c in cells[1:]]
                if all(prices):
                    i, o, w, _long, r = [value[1] for value in prices]
                    rows.append((model, i, r, w, o))
            # The additional-models section can drop older versions.
            require(any(m.startswith("claude-opus-") for m, *_ in rows))
            require(any(m.startswith("claude-sonnet-") for m, *_ in rows))
    out = {}
    for m, i, r, w, o in rows:
        require(m not in out)
        values = [i, r, w, o, o]
        require(all(v is None or v.startswith("$") for v in values))
        out[m] = {k: price(v[1:]) if v else None for k, v in zip(FIELDS, values)}
    if key != "claude":
        require(set(REVIEW[key]) <= out.keys())
    return out


def automatic_model(key, model):
    if not re.fullmatch(LABEL, model):
        return False
    if model in REVIEW.get(key, ()):
        return True
    # Only standard text families with an unambiguous billing basis.
    patterns = {
        "claude": r"claude-(?:opus|sonnet|haiku|fable)-(?:[5-9]|[1-9]\d+)-\d+",
        "openai": r"gpt-\d+(?:\.\d+)?(?:-[a-z]+)?",
        "google": r"gemini-\d+(?:\.\d+)?-(?:flash|flash-lite|pro|[a-z]+)",
        "deepseek": r"deepseek-(?:v\d+(?:\.\d+)?-)?(?:pro|flash)",
    }
    return key in patterns and bool(re.fullmatch(patterns[key], model))


def reconcile(folder, as_of):
    manifest = read((folder / "manifest.json").read_bytes())
    raw = BASE.read_bytes()
    base = read(raw)
    candidate = read(raw)
    policy = CHANNEL.read_bytes()
    deadlines = read(policy)["deadlines"]
    report = {
        "channel_sha256": digest(policy),
        "baseline": base["version"],
        "baseline_sha256": digest(raw),
        "as_of": as_of,
        "rules_sha256": digest(Path(__file__).read_bytes()),
        "sources": {},
        "changes": {},
        "review_due": sorted(
            m
            for m, d in deadlines.items()
            if datetime.fromtimestamp(d, timezone.utc).date().isoformat() <= as_of
        ),
    }
    verified = set()
    for key, url in URLS.items():
        source = report["sources"][key] = {"url": url}
        try:
            entry = manifest[key]
            require(entry["url"] == url)
            data = (folder / key).read_bytes()
            require(digest(data) == entry["sha256"])
            source.update(at=entry["at"], sha256=entry["sha256"])
            rates = (
                official(key, data.decode())
                if key in REVIEW
                else aggregate(key, read(data))
            )
        except (
            KeyError,
            IndexError,
            TypeError,
            AttributeError,
            ValueError,
            OSError,
            ArithmeticError,
        ) as exc:
            source["error"] = manifest.get(key, {}).get("error", type(exc).__name__)
            continue
        details = source["models"] = {}
        counts = Counter()
        for m in sorted(base["rates"].keys() | rates.keys()):
            old = base["rates"].get(m)
            new = rates.get(m)
            if new is None:
                status = "not_observed"
                item = {}
            else:
                invalid = new.get("invalid_fields", [])
                missing = [
                    f
                    for f in FIELDS
                    if f not in invalid
                    and new[f] is None
                    and not (f == "cache_write" and not old and key in ("google", "deepseek"))
                    and (not old or old[f] is not None)
                ]
                diff = {
                    f: [old[f], new[f]]
                    for f in FIELDS
                    if old and new[f] is not None and price(old[f]) != new[f]
                }
                status = (
                    "invalid"
                    if invalid
                    else "new"
                    if not old
                    else "changed"
                    if diff
                    else "incomplete"
                    if missing
                    else "same"
                )
                item = {
                    "missing": missing,
                    "diff": diff,
                    "rates": {f: new[f] for f in FIELDS},
                    "invalid_fields": invalid,
                }
                if (
                    automatic_model(key, m)
                    and m not in base["references"]
                    and new["input"] != "0"
                    and new["output"] != "0"
                    and not missing
                    and not invalid
                    and m not in report["review_due"]
                ):
                    verified.add(m)
                    if status in ("new", "changed"):
                        candidate["rates"][m] = {**new, "source": url}
                        report["changes"][m] = key
            details[m] = {"status": status, **item}
            counts[status] += 1
        source["counts"] = dict(counts)
    report["field_conflicts"] = {}
    observed_ids = {
        m for source in report["sources"].values() for m in source.get("models", {})
    }
    for m in sorted(observed_ids):
        fields = {}
        for f in FIELDS:
            values = {
                key: source["models"][m]["rates"][f]
                for key, source in report["sources"].items()
                if source.get("models", {}).get(m, {}).get("rates", {}).get(f)
                is not None
            }
            if len(set(values.values())) > 1:
                fields[f] = values
        if fields:
            report["field_conflicts"][m] = fields
        invalid = any(
            source.get("models", {}).get(m, {}).get("invalid_fields")
            for source in report["sources"].values()
        )
        if (fields or invalid) and m in verified:
            verified.remove(m)
            report["changes"].pop(m, None)
            candidate["rates"].pop(m, None)
            if m in base["rates"]:
                candidate["rates"][m] = base["rates"][m]
    report["verified"] = sorted(verified)
    for m in report["review_due"]:
        candidate["rates"].pop(m, None)
    candidate["references"] = {
        k: v
        for k, v in candidate["references"].items()
        if k not in report["review_due"] and v in candidate["rates"]
    }
    candidate["version"] = audit_version(candidate)
    report["candidate"] = candidate
    return report


def audit_version(catalog):
    content = {k: v for k, v in catalog.items() if k != "version"}
    return "audit-" + digest(json.dumps(content, sort_keys=True).encode())[:16]


def estimate(catalog, row):
    m = row["model"]
    tokens = row["tokens"]
    if not any(tokens.values()):
        return "zero", Decimal(0)
    if m == "unknown":
        return "unknown", None
    target = catalog["references"].get(m, m)
    rate = catalog["rates"].get(target)
    if rate is None:
        return "missing", None
    total = Decimal(0)
    for f in FIELDS:
        if tokens[f]:
            if rate[f] is None:
                return "missing_" + f, None
            total += Decimal(rate[f]) * tokens[f]
    return ("reference" if target != m else "direct"), total / 1_000_000


def impact(path, report, start, end):
    require(start <= end)
    raw = BASE.read_bytes()
    require(report["baseline_sha256"] == digest(raw))
    base = read(raw)
    candidate = report["candidate"]
    require(candidate["version"] == audit_version(candidate))
    counts = Counter()
    before = Counter()
    after = Counter()
    missing = Counter()
    changes = Counter()
    observed = {
        key: Counter()
        for key, source in report["sources"].items()
        if "models" in source
    }
    common = added = lost = Decimal(0)
    sql = """SELECT snapshot, error, success_generation=generation FROM fleet_hosts
           WHERE generation=(SELECT generation FROM fleet_meta WHERE id=1)"""
    db = sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True)
    try:
        db.execute("PRAGMA trusted_schema=OFF")
        for blob, error, current in db.execute(sql):
            counts["hosts"] += 1
            if not current or not blob:
                counts["excluded_hosts"] += 1
                continue
            snap = read(blob)
            require(
                snap["timezone"] == "Asia/Singapore"
                and snap["schema_version"] == 1
                and snap["complete"] is True
            )
            counts["last_good_after_error"] += int(error is not None)
            counts["incomplete_coverage_hosts"] += int(not snap["coverage_complete"])
            for row in snap["rows"]:
                tokens = row["tokens"]
                require(
                    set(tokens) == set(FIELDS)
                    and all(type(n) is int and 0 <= n < 2**64 for n in tokens.values())
                )
                n = sum(tokens.values())
                if row["day"] is None:
                    counts["excluded_unallocated"] += n
                    continue
                if not start <= date.fromisoformat(row["day"]) <= end:
                    continue
                counts["tokens"] += n
                m = row["model"]
                k, x = estimate(base, row)
                j, y = estimate(candidate, row)
                before[k] += n
                after[j] += n
                if y is None:
                    missing[m] += n
                elif m in report["verified"]:
                    counts["official_direct_tokens"] += n
                if x is not None and y is not None:
                    common += y - x
                elif y is not None:
                    counts["gained"] += n
                    added += y
                elif x is not None:
                    counts["lost"] += n
                    lost += x
                if (
                    base["references"].get(m, m) in report["review_due"]
                    or m in report["review_due"]
                ):
                    counts["review_due_tokens"] += n
                for key, buckets in observed.items():
                    item = report["sources"][key]["models"].get(m)
                    buckets[item["status"] if item else "not_observed"] += n
                if m in report["changes"] and m in REVIEW.get(report["changes"][m], ()):
                    changes[m] += n
        require(counts["hosts"] > counts["excluded_hosts"])
    finally:
        db.close()

    def coverage(n):
        return round(n / counts["tokens"] * 100, 4) if counts["tokens"] else None

    def summary(buckets):
        return dict(
            tokens=dict(buckets),
            coverage_pct=coverage(buckets["direct"] + buckets["reference"]),
        )

    return dict(
        start=str(start),
        end=str(end),
        counts=dict(counts),
        before=summary(before),
        after=summary(after),
        recognized_pct=coverage(counts["tokens"] - before["unknown"]),
        verified_direct_pct=coverage(counts["official_direct_tokens"]),
        source_observation_tokens=observed,
        failed_sources=sorted(set(report["sources"]) - set(observed)),
        changed_public_tokens=dict(changes),
        unpriced_token_counts=sorted(missing.values(), reverse=True),
        common_delta_usd=str(common),
        added_usd=str(added),
        lost_usd=str(lost),
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("fetch").add_argument("folder", type=Path)
    compare = commands.add_parser("compare")
    compare.add_argument("folder", type=Path)
    compare.add_argument("--as-of", type=date.fromisoformat, required=True)
    local = commands.add_parser("impact")
    local.add_argument("report", type=Path)
    local.add_argument("db", type=Path)
    local.add_argument("start", type=date.fromisoformat)
    local.add_argument("end", type=date.fromisoformat)
    args = parser.parse_args()
    failed = False
    if args.command == "fetch":
        result = fetch(args.folder)
        failed = any("error" in s for s in result.values())
    elif args.command == "compare":
        result = reconcile(args.folder, args.as_of.isoformat())
        failed = any("error" in s for s in result["sources"].values())
    else:
        result = impact(args.db, read(args.report.read_bytes()), args.start, args.end)
    print(json.dumps(result, sort_keys=True, indent=2))
    return int(failed or bool(result.get("failed_sources")))


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (
        OSError,
        ValueError,
        TypeError,
        KeyError,
        sqlite3.Error,
        ArithmeticError,
        AttributeError,
    ) as exc:
        sys.exit("pricing audit failed: " + type(exc).__name__)
