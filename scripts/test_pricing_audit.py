"""Synthetic public feeds and a temporary, WAL-backed fleet database."""

from datetime import date
import json
from pathlib import Path
import sqlite3
import tempfile
import unittest
from unittest.mock import patch

import pricing_audit as a


def row(model, day="2026-12-12", **tokens):
    return dict(model=model, day=day, tokens={k: tokens.get(k, 0) for k in a.FIELDS})


def table(lines):
    return "<table>" + "".join("<tr>" + line + "</tr>" for line in lines) + "</table>"


def google(m):
    return f"""id="{m}" title="Standard"
* Feature
* Free Tier
* Paid Tier, per 1M tokens in USD
* Input price
* free
* $4
* Output price (including thinking tokens)
* free
* $20
* Context caching price
* free
* $0.2
{{% /table %}}
"""


class AuditTests(unittest.TestCase):
    def test_units_and_zero(self):
        feeds = {p: {"models": {}} for p in a.PREFIX}
        feeds["openai"]["models"]["gpt-fixture"] = {
            "cost": {"input": 8, "cache_read": 0}
        }
        other = {
            "data": [
                {
                    "id": "openai/gpt-fixture",
                    "pricing": {"prompt": "0.000008", "input_cache_read": "0"},
                },
                {"id": "other/gpt-fixture", "pricing": {"prompt": "1"}},
            ]
        }
        actual = a.aggregate("router", other)
        self.assertEqual(a.aggregate("models", feeds), actual)
        self.assertEqual(actual["gpt-fixture"]["cache_read"], "0")
        self.assertIsNone(actual["gpt-fixture"]["cache_write"])
        other["data"][0]["pricing"]["input_cache_write"] = "0.0000000833333333333333"
        partial = a.aggregate("router", other)["gpt-fixture"]
        self.assertEqual(partial["invalid_fields"], ["cache_write"])
        self.assertEqual(partial["input"], "8")
        for n in ("-1", "0.0000000001", "NaN", "1000001"):
            with self.assertRaises(ValueError):
                a.price(n)
        with self.assertRaises(ValueError):
            a.read('{"k":1,"k":2}')

    def test_standard_only(self):
        block = (
            'component-export="TextTokenPricingTables" "tier":[0,"standard"]'
            + table(
                [
                    "Prompt caching",
                    "Model Input Output Cached input 30m write 12h write",
                ]
                + [m + " $8 $40 $0.40 $10 $20" for m in a.REVIEW["openai"]]
            )
            + "</astro-island>"
        )
        result = a.official(
            "openai", block.replace("standard", "fast").replace("$10", "$99") + block
        )
        self.assertEqual(result["gpt-6.3-astra"]["cache_write"], "10")
        for broken in (
            block + block,
            block.replace("30m", "1h"),
            block.replace("standard", "batch"),
        ):
            with self.assertRaises(ValueError):
                a.official("openai", broken)

    def test_claude_ttl(self):
        text = 'id="model-pricing">' + table(
            [
                "Model Base tokens Prompt caching",
                "Name Input Output 5m writes 1h writes Hits and refreshes",
            ]
            + [
                name + " $2 / MTok $10 / MTok $2.5 / MTok $4 / MTok $0.10 / MTok"
                for name in ("Claude Fable 5.2", "Claude Opus 5.5", "Claude Sonnet 5.5")
            ]
        )
        rate = a.official("claude", text)["claude-opus-5-5"]
        self.assertEqual(
            (rate["cache_write"], rate["cache_read"], rate["reasoning"]),
            ("2.5", "0.1", "10"),
        )

    def test_replay_deadline_and_corruption(self):
        with tempfile.TemporaryDirectory() as d, patch.object(
            a, "URLS", {"google": "https://fixture.invalid"}
        ):
            folder = Path(d)
            data = "\n## ".join(google(m) for m in a.REVIEW["google"]).encode()
            (folder / "google").write_bytes(data)
            (folder / "manifest.json").write_text(
                json.dumps(
                    {
                        "google": {
                            "url": a.URLS["google"],
                            "at": "2026-12-12T00:00:00Z",
                            "sha256": a.digest(data),
                        }
                    }
                )
            )
            first = a.reconcile(folder, "2026-12-12")
            self.assertEqual(first, a.reconcile(folder, "2026-12-12"))
            self.assertIn("gemini-4-argon", first["verified"])
            late = a.reconcile(folder, "2026-12-15")
            self.assertNotIn("gemini-4-argon", late["verified"])
            self.assertNotIn("gemini-4-argon", late["changes"])
            self.assertNotIn("gemini-4-argon", late["candidate"]["rates"])
            (folder / "google").write_bytes(b"")
            failed = a.reconcile(folder, "2026-12-12")
            self.assertIn("error", failed["sources"]["google"])
            self.assertFalse(failed["changes"])

    def test_conflicting_feeds_hold_candidate(self):
        with tempfile.TemporaryDirectory() as d, patch.object(
            a,
            "URLS",
            {"google": "https://example.org/g", "router": "https://example.org/r"},
        ):
            folder = Path(d)
            google_data = "\n## ".join(google(m) for m in a.REVIEW["google"]).encode()
            router = json.dumps(
                {
                    "data": [
                        {
                            "id": "google/gemini-4-argon",
                            "pricing": {"prompt": "0.000099"},
                        }
                    ]
                }
            ).encode()
            manifest = {}
            for k, data in [("google", google_data), ("router", router)]:
                (folder / k).write_bytes(data)
                manifest[k] = dict(
                    url=a.URLS[k], at="2026-12-12T00:00:00Z", sha256=a.digest(data)
                )
            (folder / "manifest.json").write_text(json.dumps(manifest))
            report = a.reconcile(folder, "2026-12-12")
            self.assertIn("input", report["field_conflicts"]["gemini-4-argon"])
            self.assertNotIn("gemini-4-argon", report["verified"])
            self.assertEqual(
                report["candidate"]["rates"]["gemini-4-argon"],
                a.read(a.BASE.read_bytes())["rates"]["gemini-4-argon"],
            )

    def test_local_wal_and_privacy(self):
        raw = a.BASE.read_bytes()
        catalog = a.read(raw)
        catalog["version"] = a.audit_version(catalog)
        report = dict(
            baseline_sha256=a.digest(raw),
            candidate=catalog,
            verified=[],
            changes={},
            sources={},
            review_due=[],
        )
        secret = "private-fixture"
        rows = [
            row(secret, input=4),
            row("unknown", input=2),
            row("gemini-4-argon", input=1, cache_write=1),
            row("gemini-4-hydrogen-tiered-high", output=8),
            row(secret, None, input=100),
        ]
        snap = dict(
            schema_version=1,
            timezone="Asia/Singapore",
            complete=True,
            coverage_complete=False,
            rows=rows,
        )
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "test.db"
            writer = sqlite3.connect(path)
            self.addCleanup(writer.close)
            writer.executescript("""PRAGMA journal_mode=WAL;
            CREATE TABLE fleet_meta(id,generation);
            INSERT INTO fleet_meta VALUES(1,2);
            CREATE TABLE fleet_hosts(snapshot,error,generation,success_generation);
            INSERT INTO fleet_hosts VALUES(NULL,NULL,2,1);""")
            writer.execute(
                "INSERT INTO fleet_hosts VALUES(?,?,2,2)", (json.dumps(snap), secret)
            )
            writer.commit()
            writer.execute("DELETE FROM fleet_hosts")
            day = date(2026, 12, 12)
            result = a.impact(path, report, day, day)
            self.assertNotIn(secret, json.dumps(result))
            self.assertEqual(result["before"]["coverage_pct"], 50)
            self.assertEqual(result["counts"]["last_good_after_error"], 1)
            self.assertEqual(result["counts"]["excluded_hosts"], 1)
            self.assertEqual(result["counts"]["excluded_unallocated"], 100)
            self.assertEqual(result["after"]["tokens"]["missing_cache_write"], 2)
            self.assertIsNone(
                a.impact(path, report, date.min, date.min)["after"]["coverage_pct"]
            )
            writer.rollback()
            writer.close()


if __name__ == "__main__":
    unittest.main()
