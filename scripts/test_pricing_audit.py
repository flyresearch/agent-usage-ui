"""Synthetic public feeds and a temporary, WAL-backed fleet database."""

from datetime import date
import json
from pathlib import Path
import sqlite3
import tempfile
import unittest
from unittest.mock import patch

import apply_price_audit as ap
import pricing_audit as a


def row(model, day="2026-12-12", **tokens):
    return dict(model=model, day=day, tokens={k: tokens.get(k, 0) for k in a.FIELDS})


def table(lines):
    return "<table>" + "".join("<tr>" + line + "</tr>" for line in lines) + "</table>"


def google(m, title="Gemini Fixture", inp="$4", out="$20", cache="$0.2"):
    return f"""## {title} {{#{m}}}

Standard

<table>
<thead><tr><th>Feature</th><th>Free Tier</th><th>Paid Tier, per 1M tokens in USD</th></tr></thead>
<tbody>
<tr><th>Input price</th><th>Free of charge</th><th>{inp}</th></tr>
<tr><td>Output price (including thinking tokens)</td><td>Free of charge</td><td>{out}</td></tr>
<tr><td>Context caching price</td><td>Free of charge</td><td>{cache} Implicit caching only.</td></tr>
</tbody>
</table>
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
                + [
                    f"{m} Short $8.00 Long $16.00 Short $40.00 Long $60.00 Short $0.40 Long $0.80 Short $10.00 Long $20.00 Short $20.00 Long $40.00"
                    for m in a.REVIEW["openai"]
                ]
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
                "".join(f"<td>{c}</td>" for c in (
                    name, "$2 / MTok", "$10 / MTok", "$2.5 / MTok", "$4 / MTok", "$0.10 / MTok"
                ))
                for name in ("Claude Fable 5.2", "Claude Opus 5.5", "Claude Sonnet 5.5")
            ]
        )
        rate = a.official("claude", text)["claude-opus-5-5"]
        self.assertEqual(
            (rate["cache_write"], rate["cache_read"], rate["reasoning"]),
            ("2.5", "0.1", "10"),
        )

    def test_new_claude_versions_reach_catalog_once(self):
        def quote(name):
            cells = [name, "$4 / MTok", "$20 / MTok", "$5 / MTok", "$8 / MTok", "$0.20 / MTok"]
            return "".join(f"<td>{cell}</td>" for cell in cells)

        text = 'id="model-pricing">' + table([
            "Model Base tokens Prompt caching",
            "Name Input Output 5m writes 1h writes Hits and refreshes",
            quote("<a>Claude Opus 8.7</a><span>Example description</span>"),
            quote("Claude Sonnet 8.7"),
            quote("Claude Sonnet 8.7 Preview"),
            quote("Claude Haiku 8.7").replace("$4 / MTok", "$4 / MTok above 100K"),
        ])
        with tempfile.TemporaryDirectory() as d, patch.object(
            a, "URLS", {"claude": "https://example.invalid/claude"}
        ):
            folder = Path(d)
            (folder / "claude").write_text(text)
            (folder / "manifest.json").write_text(json.dumps({
                "claude": dict(url=a.URLS["claude"], at="2026-12-22T00:00:00Z", sha256=a.digest(text.encode()))
            }))
            report = a.reconcile(folder, "2026-12-22")
            updated, applied = ap.apply_changes(report, a.read(a.BASE.read_bytes()))
            self.assertEqual(applied, ["claude-opus-8-7", "claude-sonnet-8-7"])
            self.assertEqual(updated["rates"]["claude-opus-8-7"]["cache_write"], "5")
            self.assertEqual(ap.apply_changes(report, updated), (None, []))
            with self.assertRaises(ValueError):
                a.official("claude", text.replace("5m writes", "15m writes"))

    def test_deepseek_peak_and_fail_closed(self):
        html_doc = table(
            [
                "<th>MODEL</th><th>deepseek-flash (1)</th><th>deepseek-v4-pro</th><th>deepseek-v4.1-pro</th>",
                "<td>PRICING (2)</td><td>1M INPUT TOKENS (CACHE HIT)</td><td>OFF-PEAK</td><td>$0.003</td><td>$0.022</td><td>$0.03</td>",
                "<td>PEAK</td><td>$0.006</td><td>$0.044</td><td>$0.06</td>",
                "<td>1M INPUT TOKENS (CACHE MISS)</td><td>OFF-PEAK</td><td>$0.15</td><td>$0.66</td><td>$1.0</td>",
                "<td>PEAK</td><td>$0.3</td><td>$1.32</td><td>$2.0</td>",
                "<td>1M OUTPUT TOKENS</td><td>OFF-PEAK</td><td>$0.6</td><td>$1.98</td><td>$3.0</td>",
                "<td>PEAK</td><td>$1.2</td><td>$3.96</td><td>$6.0</td>",
            ]
        )
        parsed = a.official("deepseek", html_doc)
        self.assertEqual(parsed["deepseek-flash"]["input"], "0.3")
        self.assertEqual(parsed["deepseek-flash"]["cache_read"], "0.006")
        self.assertIsNone(parsed["deepseek-flash"]["cache_write"])
        self.assertEqual(parsed["deepseek-flash"]["output"], "1.2")
        self.assertEqual(parsed["deepseek-flash"]["reasoning"], "1.2")
        self.assertEqual(parsed["deepseek-v4-pro"]["input"], "1.32")
        self.assertEqual(parsed["deepseek-v4.1-pro"]["output"], "6")
        with self.assertRaises(ValueError):
            a.official("deepseek", html_doc.replace("PEAK", "STANDARD"))
        with self.assertRaises(ValueError):
            a.official("deepseek", html_doc.replace("deepseek-v4-pro", "deepseek-other"))

    def test_google_discovery_and_fail_closed(self):
        discovered = google("gemini-new-preview", title="Gemini New Preview", inp="$1.25", out="$6", cache="$0.05")
        audio = "## Gemini Audio Fixture {#gemini-audio-fixture}\n\nStandard\n\n<table><tr><th>Feature</th><th>Free Tier</th><th>Per minute</th></tr></table>\n"
        text = "\n\n".join([*(google(m) for m in a.REVIEW["google"]), discovered, audio])
        parsed = a.official("google", text)
        self.assertIn("gemini-helium", parsed)
        self.assertEqual(parsed["gemini-new-preview"]["input"], "1.25")
        self.assertEqual(parsed["gemini-new-preview"]["cache_read"], "0.05")
        self.assertIsNone(parsed["gemini-new-preview"]["cache_write"])
        self.assertNotIn("gemini-audio-fixture", parsed)
        with self.assertRaises(ValueError):
            a.official("google", text.replace("{#gemini-helium}", "{#gemini-other}"))

    def test_replay_deadline_and_corruption(self):
        with tempfile.TemporaryDirectory() as d, patch.object(
            a, "URLS", {"google": "https://fixture.invalid"}
        ):
            folder = Path(d)
            data = "\n\n".join(google(m) for m in a.REVIEW["google"]).encode()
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
            self.assertIn("gemini-helium", first["verified"])
            late = a.reconcile(folder, "2026-12-15")
            self.assertIn("gemini-4-argon", late["review_due"])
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
            google_data = "\n\n".join(google(m) for m in a.REVIEW["google"]).encode()
            router = json.dumps(
                {
                    "data": [
                        {
                            "id": "google/gemini-helium",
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
            self.assertIn("input", report["field_conflicts"]["gemini-helium"])
            self.assertNotIn("gemini-helium", report["verified"])
            self.assertEqual(
                report["candidate"]["rates"]["gemini-helium"],
                a.read(a.BASE.read_bytes())["rates"]["gemini-helium"],
            )

    def test_invalid_secondary_price_blocks_automatic_addition(self):
        model = "gemini-8-flash-lite"
        with tempfile.TemporaryDirectory() as d, patch.object(
            a, "URLS", {"google": "https://example.org/g", "router": "https://example.org/r"}
        ):
            folder = Path(d)
            public = "\n\n".join(google(m) for m in (*a.REVIEW["google"], model))
            feeds = {
                "google": public.encode(),
                "router": json.dumps({"data": [{
                    "id": "google/" + model,
                    "pricing": {"prompt": "0.000004", "input_cache_write": "invalid"},
                }]}).encode(),
            }
            manifest = {}
            for key, data in feeds.items():
                (folder / key).write_bytes(data)
                manifest[key] = dict(url=a.URLS[key], at="2026-12-22T00:00:00Z", sha256=a.digest(data))
            (folder / "manifest.json").write_text(json.dumps(manifest))
            report = a.reconcile(folder, "2026-12-22")
            self.assertEqual(report["sources"]["google"]["models"][model]["status"], "new")
            self.assertEqual(report["sources"]["router"]["models"][model]["invalid_fields"], ["cache_write"])
            self.assertNotIn(model, report["verified"])
            self.assertNotIn(model, report["changes"])
            self.assertNotIn(model, report["candidate"]["rates"])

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


    def test_apply_price_audit(self):
        self.assertEqual(
            ap.bump_version("2026-12-19.standard-v12", "2026-12-20"),
            "2026-12-20.standard-v13",
        )
        base = {
            "version": "2026-12-19.standard-v12",
            "rates": {
                "gemini-helium": {"input": "1.5", "cache_read": "0.075", "cache_write": None, "output": "7.5", "reasoning": "7.5", "source": "https://ai.google.dev/gemini-api/docs/pricing"},
                "gpt-6-luna": {"input": "0.1", "cache_read": "0.01", "cache_write": "0.125", "output": "0.5", "reasoning": "0.5", "source": "https://developers.openai.com/api/docs/pricing"},
            },
            "references": {},
        }
        updated_helium = dict(base["rates"]["gemini-helium"], input="1.2")
        report = {
            "as_of": "2026-12-20",
            "baseline": base["version"],
            "verified": ["gemini-helium"],
            "changes": {"gemini-helium": "google", "gpt-6-luna": "openai"},
            "field_conflicts": {"gpt-6-luna": {"input": {"openai": "0.2", "router": "0.1"}}},
            "review_due": ["gemini-4-argon"],
            "sources": {
                "google": {"models": {"gemini-new": {"status": "new"}}},
                "openai": {"error": "ValueError"},
            },
            "candidate": {"rates": {"gemini-helium": updated_helium, "gpt-6-luna": dict(base["rates"]["gpt-6-luna"], input="0.2")}},
        }
        updated, applied = ap.apply_changes(report, base)
        self.assertEqual(applied, ["gemini-helium"])
        self.assertEqual(updated["version"], "2026-12-20.standard-v13")
        self.assertEqual(updated["rates"]["gemini-helium"]["input"], "1.2")
        self.assertEqual(updated["rates"]["gpt-6-luna"]["input"], "0.1")
        body = ap.format_issue_body(report, applied)
        self.assertIn("openai", body)
        self.assertIn("gemini-new", body)
        self.assertIn("gemini-4-argon", body)
        self.assertIsNone(
            ap.format_issue_body({"as_of": "2026-12-20", "sources": {}, "review_due": [], "field_conflicts": {}})
        )


if __name__ == "__main__":
    unittest.main()
