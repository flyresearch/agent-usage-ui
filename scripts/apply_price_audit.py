"""Apply verified, conflict-free audit changes to prices-v1.json and build issue summaries."""

import argparse
import copy
import json
from pathlib import Path
import re
import sys

import pricing_audit as audit

OFFICIAL = ("openai", "claude", "google", "deepseek")


def bump_version(version, as_of):
    match = re.fullmatch(r"\d{4}-\d{2}-\d{2}\.(.+)-v(\d+)", version)
    if not match:
        raise ValueError(f"unsupported catalog version: {version}")
    prefix, rev = match.groups()
    return f"{as_of}.{prefix}-v{int(rev) + 1}"


def apply_changes(report, base_catalog):
    """Return (updated_catalog_or_none, applied_models) for verified changes only."""
    verified = set(report.get("verified", ()))
    conflicts = set(report.get("field_conflicts", ()))
    review_due = set(report.get("review_due", ()))
    changes = report.get("changes", {})
    candidate_rates = report.get("candidate", {}).get("rates", {})
    applied = []
    updated = copy.deepcopy(base_catalog)
    for model in sorted(changes):
        if (
            model not in verified
            or model in conflicts
            or model in review_due
            or model in base_catalog.get("references", {})
        ):
            continue
        new_rate = candidate_rates.get(model)
        if not new_rate:
            continue
        if updated["rates"].get(model) == new_rate:
            continue
        updated["rates"][model] = new_rate
        applied.append(model)
    if not applied:
        return None, []
    updated["version"] = bump_version(base_catalog["version"], report["as_of"])
    return updated, applied


def format_pr_body(report, applied, new_version):
    lines = [
        f"Automated update of `prices-v1.json` to `{new_version}` from verified official pricing sources (`{report['as_of']}`).",
        "",
        "### Updated models",
    ]
    for model in applied:
        source_key = report["changes"].get(model, "official")
        lines.append(f"- `{model}` (verified via `{source_key}`)")
    if report.get("field_conflicts"):
        lines.append("")
        lines.append(
            f"Note: {len(report['field_conflicts'])} model(s) have cross-source differences and were held back from this PR."
        )
    lines.append("")
    lines.append("Please review before merging. Once merged to `main`, desktop clients fetching `prices-v1.json` over HTTPS will pick up these rates.")
    return "\n".join(lines) + "\n"


def format_issue_body(report, applied=()):
    failed = {
        name: source["error"]
        for name, source in report.get("sources", {}).items()
        if "error" in source
    }
    discoveries = {}
    for name in OFFICIAL:
        models = report.get("sources", {}).get(name, {}).get("models", {})
        new = sorted(m for m, info in models.items() if info["status"] == "new")
        changed = sorted(m for m, info in models.items() if info["status"] == "changed")
        if new or changed:
            discoveries[name] = (new, changed)
    review_due = sorted(report.get("review_due", ()))
    if not failed and not discoveries and not review_due and not applied:
        return None
    lines = [
        f"Latest automated price audit (`{report['as_of']}`, baseline `{report.get('baseline', 'unknown')}`).",
        "",
    ]
    if failed:
        lines.append("### Failed sources")
        for name, err in sorted(failed.items()):
            lines.append(f"- `{name}`: `{err}`")
        lines.append("")
    if applied:
        lines.append("### Auto-PR updates prepared")
        for model in applied:
            lines.append(f"- `{model}`")
        lines.append("")
    if discoveries:
        lines.append("### Official discoveries")
        for name, (new, changed) in sorted(discoveries.items()):
            if new:
                lines.append(f"- **{name}** new: " + ", ".join(f"`{m}`" for m in new))
            if changed:
                lines.append(f"- **{name}** changed: " + ", ".join(f"`{m}`" for m in changed))
        lines.append("")
    if review_due:
        lines.append("### Review due")
        lines.append(", ".join(f"`{m}`" for m in review_due))
        lines.append("")
    lines.append(f"Cross-source conflicts: {len(report.get('field_conflicts', {}))}")
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("report", type=Path)
    parser.add_argument("--catalog", type=Path, default=audit.BASE)
    parser.add_argument("--pr-body", type=Path)
    parser.add_argument("--issue-body", type=Path)
    parser.add_argument("--apply", action="store_true")
    args = parser.parse_args()

    report = audit.read(args.report.read_bytes())
    base_catalog = audit.read(args.catalog.read_bytes())
    updated, applied = apply_changes(report, base_catalog)
    if args.apply and updated is not None:
        args.catalog.write_text(
            json.dumps(updated, indent=2, sort_keys=True) + "\n"
        )
    if args.pr_body and updated is not None:
        args.pr_body.write_text(format_pr_body(report, applied, updated["version"]))
    issue = format_issue_body(report, applied)
    if args.issue_body and issue is not None:
        args.issue_body.write_text(issue)
    print(
        json.dumps(
            {
                "applied": applied,
                "version": updated["version"] if updated else None,
                "issue": issue is not None,
            }
        )
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
