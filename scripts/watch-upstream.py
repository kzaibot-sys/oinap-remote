#!/usr/bin/env python3
"""Watches the upstream of the fork and opens issues in this repository.

    scripts/watch-upstream.py                 # daily, from .github/workflows/upstream-watch.yml
    scripts/watch-upstream.py --self-test     # three cases on recorded answers (tests/fixtures/*.json)

What it compares:
  * `tag=` of UPSTREAM with `releases/latest` of rustdesk/rustdesk, and `server_tag=` of UPSTREAM with
    `releases/latest` of rustdesk/rustdesk-server;
  * the published security advisories of rustdesk/rustdesk newer than the release we are on.

What it opens (GITHUB_REPOSITORY, GITHUB_TOKEN; never twice, an issue with the same title in any state
is found first):
  * `Upstream <tag>` (for the server `Upstream rustdesk-server <tag>`), label `upstream`, plus `security`
    when the release text matches security|CVE|vulnerab|RCE|bypass;
  * `Security: <GHSA-id>`, labels `upstream` and `security`.

Only the standard library is used. Exit 0 also when issues were opened; 1 when the API fails.
"""
import json
import os
import re
import sys
import urllib.error
import urllib.parse
import urllib.request

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
API = "https://api.github.com"
CLIENT = "rustdesk/rustdesk"
SERVER = "rustdesk/rustdesk-server"
SECURITY_WORDS = re.compile(r"security|CVE|vulnerab|RCE|bypass", re.IGNORECASE)
LABELS = {
    "upstream": ("0e8a16", "A new upstream release or advisory"),
    "security": ("b60205", "Security fix to carry (beta in 72 h, stable after a day on beta)"),
}


class GitHub:
    """The calls the watcher makes; the self-test replaces this class."""

    def __init__(self, token, repo):
        self.token = token
        self.repo = repo

    def request(self, method, path, body=None):
        data = json.dumps(body).encode() if body is not None else None
        req = urllib.request.Request(API + path, data=data, method=method)
        req.add_header("Accept", "application/vnd.github+json")
        req.add_header("X-GitHub-Api-Version", "2022-11-28")
        req.add_header("User-Agent", "oinap-remote-upstream-watch")
        if self.token:
            req.add_header("Authorization", f"Bearer {self.token}")
        if data is not None:
            req.add_header("Content-Type", "application/json")
        with urllib.request.urlopen(req, timeout=30) as resp:
            return json.load(resp)

    def get(self, path):
        return self.request("GET", path)

    def existing_titles(self):
        titles = set()
        page = 1
        while True:
            items = self.get(f"/repos/{self.repo}/issues?state=all&per_page=100&page={page}")
            titles.update(i["title"] for i in items if "pull_request" not in i)
            if len(items) < 100:
                return titles
            page += 1

    def ensure_labels(self):
        for name, (color, description) in LABELS.items():
            try:
                self.request("POST", f"/repos/{self.repo}/labels",
                             {"name": name, "color": color, "description": description})
            except urllib.error.HTTPError as e:
                if e.code != 422:  # already exists
                    raise

    def create_issue(self, title, body, labels):
        self.request("POST", f"/repos/{self.repo}/issues", {"title": title, "body": body, "labels": labels})


def read_upstream(path):
    values = {}
    with open(path, encoding="utf-8") as f:
        for line in f:
            if "=" in line and not line.lstrip().startswith("#"):
                key, _, value = line.rstrip("\n").partition("=")
                values[key.strip()] = value.strip()
    return values


def version_key(tag):
    """1.5.10 sorts after 1.5.9; a tag with no numbers sorts first."""
    return tuple(int(n) for n in re.findall(r"\d+", tag)[:4])


def newer(latest, pinned):
    return version_key(latest) > version_key(pinned)


def plan_issues(gh, upstream):
    """The issues to open: [(title, body, labels)]; reads only."""
    plan = []
    pinned = upstream["tag"]
    server_pinned = upstream.get("server_tag", "")
    for repo, pin, prefix in ((CLIENT, pinned, "Upstream"), (SERVER, server_pinned, "Upstream rustdesk-server")):
        if not pin:
            continue
        latest = gh.get(f"/repos/{repo}/releases/latest")
        tag = latest["tag_name"]
        if not newer(tag, pin):
            continue
        text = f"{latest.get('name') or ''}\n{latest.get('body') or ''}"
        labels = ["upstream"] + (["security"] if SECURITY_WORDS.search(text) else [])
        body = (
            f"{repo} has released {tag}; this fork is on {pin}.\n\n{latest.get('html_url', '')}\n\n"
            "Order: `scripts/rebase.sh <tag>`, `scripts/apply.sh`, fix conflicts in `work/`, "
            "`scripts/export-patches.sh`, update `docs/UPSTREAM-INVENTORY.md`, CI, tag `v<new>-oinap.1`, beta "
            "(docs/UPSTREAM.md)."
        )
        plan.append((f"{prefix} {tag}", body, labels))
    since = gh.get(f"/repos/{CLIENT}/releases/tags/{pinned}").get("published_at") or ""
    for adv in gh.get(f"/repos/{CLIENT}/security-advisories"):
        if (adv.get("published_at") or "") <= since:
            continue
        ghsa = adv["ghsa_id"]
        body = (
            f"{adv.get('summary', '')}\n\nSeverity: {adv.get('severity')}  CVE: {adv.get('cve_id')}\n"
            f"{adv.get('html_url', '')}\n\nSecurity fix: beta within 72 h of the upstream release, stable after a day "
            "on beta with `update_rolled_back` = 0 (docs/UPSTREAM.md)."
        )
        plan.append((f"Security: {ghsa}", body, ["upstream", "security"]))
    return plan


def run(gh, upstream):
    plan = plan_issues(gh, upstream)
    existing = gh.existing_titles()
    opened = []
    labels_ready = False
    for title, body, labels in plan:
        if title in existing:
            continue
        if not labels_ready:
            gh.ensure_labels()
            labels_ready = True
        gh.create_issue(title, body, labels)
        existing.add(title)
        opened.append((title, labels))
    return opened


class FakeGitHub:
    def __init__(self, case):
        self.api = case["api"]
        self.titles = set(case.get("existing_titles", []))
        self.created = []

    def get(self, path):
        return self.api[path]

    def existing_titles(self):
        return set(self.titles)

    def ensure_labels(self):
        pass

    def create_issue(self, title, body, labels):
        self.created.append((title, labels))


def self_test():
    fixtures = os.path.join(ROOT, "tests", "fixtures")
    names = sorted(n for n in os.listdir(fixtures) if n.startswith("watch-") and n.endswith(".json"))
    if len(names) < 3:
        print("self-test: fewer than three fixtures in tests/fixtures", file=sys.stderr)
        return 1
    failed = 0
    for name in names:
        with open(os.path.join(fixtures, name), encoding="utf-8") as f:
            case = json.load(f)
        gh = FakeGitHub(case)
        opened = run(gh, case["upstream"])
        got = [{"title": t, "labels": l} for t, l in opened]
        want = case["expect"]
        ok = got == want and gh.created == [(t, l) for t, l in opened]
        # The same answers a second time: whatever was opened is found by its title, nothing twice.
        gh.titles |= {t for t, _ in opened}
        ok = ok and run(gh, case["upstream"]) == []
        print(f"{'ok  ' if ok else 'FAIL'} {name}: {case['name']}: {got}")
        if not ok:
            print(f"       expected {want}", file=sys.stderr)
            failed += 1
    return 1 if failed else 0


def main(argv):
    if argv[1:] == ["--self-test"]:
        return self_test()
    if len(argv) != 1:
        print(__doc__, file=sys.stderr)
        return 64
    repo = os.environ.get("GITHUB_REPOSITORY")
    if not repo:
        print("watch-upstream: GITHUB_REPOSITORY is not set", file=sys.stderr)
        return 64
    gh = GitHub(os.environ.get("GITHUB_TOKEN"), repo)
    try:
        opened = run(gh, read_upstream(os.path.join(ROOT, "UPSTREAM")))
    except (urllib.error.URLError, KeyError) as e:
        print(f"watch-upstream: {e}", file=sys.stderr)
        return 1
    for title, labels in opened:
        print(f"opened: {title} {labels}")
    if not opened:
        print("nothing new")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
