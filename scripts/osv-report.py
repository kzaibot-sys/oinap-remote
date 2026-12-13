#!/usr/bin/env python3
"""Opens an issue labelled `security` for every high or critical finding of an osv-scanner JSON report.

    scripts/osv-report.py osv.json            # GITHUB_REPOSITORY, GITHUB_TOKEN
    scripts/osv-report.py --self-test         # tests/fixtures/osv-report.json

High or critical: the group's max_severity (CVSS) is 7.0 or more, or the advisory says HIGH or CRITICAL.
Title `Security: <id> in <package> <version>`; an issue with that title in any state is not opened again.
"""
import importlib.util
import json
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def load_watcher():
    spec = importlib.util.spec_from_file_location("watch_upstream", os.path.join(ROOT, "scripts", "watch-upstream.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def findings(report):
    """[(title, body)] of the high and critical findings, one per vulnerability group of a package."""
    out = []
    for result in report.get("results", []):
        source = (result.get("source") or {}).get("path", "")
        for pkg in result.get("packages", []):
            name = pkg["package"]["name"]
            version = pkg["package"]["version"]
            by_id = {v["id"]: v for v in pkg.get("vulnerabilities", [])}
            for group in pkg.get("groups", []):
                try:
                    score = float(group.get("max_severity") or 0)
                except ValueError:
                    score = 0.0
                ids = group.get("ids", [])
                words = {
                    str((by_id.get(i, {}).get("database_specific") or {}).get("severity", "")).upper() for i in ids
                }
                if score < 7.0 and not words & {"HIGH", "CRITICAL"}:
                    continue
                first = ids[0] if ids else "unknown"
                summary = (by_id.get(first, {}).get("summary")) or ""
                body = (
                    f"{name} {version} ({source})\n\n{summary}\n\nIDs: {', '.join(ids)}\nMax severity: "
                    f"{group.get('max_severity')}\n\nFound by the weekly osv-scanner run (.github/workflows/osv.yml)."
                )
                out.append((f"Security: {first} in {name} {version}", body))
    return out


def self_test():
    with open(os.path.join(ROOT, "tests", "fixtures", "osv-report.json"), encoding="utf-8") as f:
        got = [t for t, _ in findings(json.load(f))]
    want = ["Security: GHSA-high-0001 in tokio 1.0.0", "Security: GHSA-crit-0002 in some_dart 2.3.4"]
    print(("ok   " if got == want else "FAIL ") + f"osv-report fixture: {got}")
    return 0 if got == want else 1


def main(argv):
    if argv[1:] == ["--self-test"]:
        return self_test()
    if len(argv) != 2:
        print(__doc__, file=sys.stderr)
        return 64
    watcher = load_watcher()
    with open(argv[1], encoding="utf-8") as f:
        found = findings(json.load(f))
    gh = watcher.GitHub(os.environ.get("GITHUB_TOKEN"), os.environ["GITHUB_REPOSITORY"])
    existing = gh.existing_titles()
    gh.ensure_labels()
    for title, body in found:
        if title not in existing:
            gh.create_issue(title, body, ["security"])
            print(f"opened: {title}")
    print(f"{len(found)} high or critical finding(s)")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
