"""Audit the real Minimal payload without executing it or modifying releases."""
from datetime import datetime, timedelta, timezone
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import sys
import urllib.parse
import urllib.request

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from publish import BOT, HASH, REPO, SHA, TAG, api, require
from resolve import resolve

RECEIPT = HERE / "verified-release.json"
INTERVAL = timedelta(days=28)
LIMIT = 64 << 20


class AssetRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        target = urllib.parse.urlsplit(newurl)
        require(req.host == "github.com" and target.scheme == "https"
                and target.netloc == "release-assets.githubusercontent.com"
                and not target.fragment, "Unexpected asset redirect")
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def download(url, size):
    # This opener never receives a token or a cookie jar.
    request = urllib.request.Request(url, headers={"User-Agent": "WinRust-Minimal-Audit",
                                                 "Accept": "application/octet-stream"})
    with urllib.request.build_opener(AssetRedirect).open(request, timeout=90) as response:
        require(response.status == 200, "Download failed")
        return response.read(size + 1)


def metadata(release):
    version = release["tag_name"].removeprefix("minimal-")
    require(re.fullmatch(TAG, version) and release["tag_name"] == "minimal-" + version
            and not release["draft"] and not release["prerelease"] and release["published_at"]
            and release["html_url"] == f"https://github.com/{REPO}/releases/tag/minimal-{version}"
            and release["author"]["id"] == 41898282 and release["author"]["login"] == BOT,
            "Expected a stable Minimal release")
    recipe = release["target_commitish"]
    profile, tag, upstream, digest, run = release["body"].rstrip("\r\n").split(" ")
    require(profile == "minimal-4" and tag == version and re.fullmatch(SHA, upstream)
            and re.fullmatch(SHA, recipe) and re.fullmatch(HASH, digest)
            and re.fullmatch("[1-9][0-9]{0,18}", run), "Unexpected release metadata")
    name = f"WinRust-Minimal-{version}-x64.exe"
    url = f"https://github.com/{REPO}/releases/download/minimal-{version}/{name}"
    asset, = [a for a in release["assets"] if a["name"] == name]
    require(asset["state"] == "uploaded" and asset["browser_download_url"] == url
            and asset["uploader"]["id"] == 41898282 and asset["uploader"]["login"] == BOT
            and asset["digest"] == "sha256:" + digest and 1024 <= asset["size"] <= LIMIT,
            "Invalid executable metadata")
    return dict(version=version, sha256=digest, size=asset["size"], upstream_commit=upstream,
                recipe=recipe, build_run=int(run)), url


def audit(previous, release, now):
    expected, url = metadata(release)
    if previous:
        checked = datetime.fromisoformat(previous["checked_utc"])
        require(checked.tzinfo is not None and checked <= now, "Invalid verification date")
        if previous["version"] == expected["version"]:
            require(all(previous.get(k) == v for k, v in expected.items()), "Published build changed")
            if now - checked < INTERVAL:
                return None
    require(resolve(expected["version"]) == expected["upstream_commit"], "Upstream tag changed")
    payload = download(url, expected["size"])
    require(len(payload) == expected["size"] and sha256(payload).hexdigest() == expected["sha256"],
            "Public download did not match the release")
    return dict(expected, checked_utc=now.isoformat(timespec="seconds"))


def main():
    require(os.environ["GITHUB_REPOSITORY"] == REPO and os.environ["GITHUB_REF"] == "refs/heads/main",
            "Wrong maintenance target")
    require(not RECEIPT.is_symlink(), "Invalid receipt path")
    old = json.loads(RECEIPT.read_text("utf-8")) if RECEIPT.exists() else None
    record = audit(old, api("releases/latest"), datetime.now(timezone.utc))
    if not record:
        print("Current Minimal payload already verified within 28 days")
        return
    print("Verified anonymous public download", record["version"], record["sha256"])
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as out:
        print("receipt=" + json.dumps(record, sort_keys=True), file=out)


if __name__ == "__main__":
    main()
