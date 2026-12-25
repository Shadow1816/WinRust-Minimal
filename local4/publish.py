"""Plan WinRust builds and publish only complete, validated Minimal releases."""
from datetime import datetime, timedelta, timezone
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import sys
import urllib.error
import urllib.parse
import urllib.request

REPO = "Shadow1816/WinRust-Minimal"
OFFICIAL = "HuhDept/WinRust"
API = f"https://api.github.com/repos/{REPO}/"
UPLOAD = f"https://uploads.github.com/repos/{REPO}/"
TAG = r"v(?:0|[1-9][0-9]{0,8})(?:\.(?:0|[1-9][0-9]{0,8})){2}"
BOT = "github-actions[bot]"
SHA = r"[0-9a-f]{40}"
HASH = r"[0-9a-f]{64}"


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        raise ValueError("Unexpected GitHub redirect")


def api(path, method="GET", *, fields=None, binary=None, missing=False, official=False):
    require(method in ("GET", "POST", "PATCH") and ".." not in path, "Invalid request")
    writing = method != "GET"
    require(not writing or ("GH_WRITE" in os.environ and not official), "Read-only request")
    base = UPLOAD if binary is not None else API
    if official:
        base = f"https://api.github.com/repos/{OFFICIAL}/"
    url = base + path
    headers = {"Accept": "application/vnd.github+json", "User-Agent": "WinRust-Minimal"}
    # A publish token is never sent when querying the upstream repository.
    if not official or "GH_READ" in os.environ:
        token = os.environ["GH_WRITE" if "GH_WRITE" in os.environ else "GH_READ"]
        headers["Authorization"] = "Bearer " + token
    data = binary
    if fields is not None:
        headers["Content-Type"] = "application/json"
        data = json.dumps(fields).encode("utf-8")
    elif binary is not None:
        headers["Content-Type"] = "application/octet-stream"
    req = urllib.request.Request(url, method=method, headers=headers, data=data)
    try:
        with urllib.request.build_opener(NoRedirect).open(req, timeout=90) as response:
            require(response.status == (201 if method == "POST" else 200) and response.url == url,
                    "Unexpected GitHub response")
            return json.load(response)
    except urllib.error.HTTPError as error:
        if missing and error.code == 404 and method == "GET":
            return None
        raise


def exists(tag):
    release = api("releases/tags/" + tag, missing=True)
    if release is not None:
        require(release["tag_name"] == tag and not release["draft"]
                and not release["prerelease"] and release["published_at"],
                "Unexpected existing release. Inspect it before retrying.")
        return True
    require(api("git/ref/tags/" + tag, missing=True) is None,
            "The release tag already exists without a public release. Inspect it before retrying.")
    return False


def recent_failure(version, recipe):
    if os.environ["GITHUB_EVENT_NAME"] != "schedule":
        return False
    cutoff = datetime.now(timezone.utc) - timedelta(hours=20)
    path = f"actions/workflows/release.yml/runs?status=failure&head_sha={recipe}&per_page=6"
    for run in api(path)["workflow_runs"]:
        if run["head_sha"] != recipe or run["head_branch"] != "main":
            continue
        if datetime.fromisoformat(run["created_at"].replace("Z", "+00:00")) < cutoff:
            continue
        jobs = api(f"actions/runs/{int(run['id'])}/jobs?per_page=20")["jobs"]
        if any(j["name"] == "Build Minimal " + version and j["conclusion"] == "failure" for j in jobs):
            return True
    return False


def version_key(tag):
    require(re.fullmatch(TAG, tag), "Unexpected version format")
    return tuple(map(int, tag[1:].split(".")))


def choose(recipe):
    # Never delay a new official stable build for an older or broken version.
    latest = api("releases/latest", official=True)
    version = latest["tag_name"]
    require(re.fullmatch(TAG, version) and latest["published_at"] and not latest["draft"]
            and not latest["prerelease"] and latest["html_url"] ==
            f"https://github.com/{OFFICIAL}/releases/tag/{version}", "Expected an official stable release")
    require(version_key(version) >= (0, 8, 9), "Unsupported upstream release")
    if not exists("minimal-" + version) and not recent_failure(version, recipe):
        print("New stable release", version)
        return version

    # The client requests its installed version exactly. Recover an intermediate
    # stable release if multiple updates landed between two scheduled runs.
    recent = api("releases?per_page=30", official=True)
    candidates = set()
    for row in recent:
        tag = row["tag_name"]
        if (row["draft"] or row["prerelease"] or not row["published_at"] or
                not re.fullmatch(TAG, tag) or
                row["html_url"] != f"https://github.com/{OFFICIAL}/releases/tag/{tag}"):
            continue
        if (0, 8, 9) <= version_key(tag) < version_key(version):
            candidates.add(tag)
    if candidates:
        done = {r["tag_name"] for r in api("releases?per_page=50")
                if r["published_at"] and not r["draft"] and not r["prerelease"]}
        for tag in sorted(candidates, key=version_key, reverse=True):
            key = "minimal-" + tag
            if key not in done and not exists(key) and not recent_failure(tag, recipe):
                print("Missing intermediate release", tag)
                return tag
    print("No pending stable builds available", version)
    return None


def plan(recipe):
    version = choose(recipe)
    build = "yes" if version else "no"
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as out:
        print("build=" + build, "version=" + (version or ""), sep="\n", file=out)


def files(version, commit, expected):
    folder = Path("checked")
    limits = {"rust-explorer.exe": 64 << 20, "LICENSE-MIT": 128 << 10, "manifest.json": 4096}
    require(folder.is_dir() and not folder.is_symlink() and
            {p.name for p in folder.iterdir()} == set(limits), "Unexpected artifact layout")
    payload = {}
    for name, limit in limits.items():
        p = folder / name
        require(p.is_file() and not p.is_symlink() and 0 < p.stat().st_size <= limit, "Bad artifact")
        payload[name] = p.read_bytes()
    exe = payload.pop("rust-explorer.exe")
    require(sha256(exe).hexdigest() == expected, "The EXE digest changed")
    p = int.from_bytes(exe[60:64], "little")
    require(len(exe) >= 1024 and exe.startswith(b"MZ") and exe[p:p+6] == b"PE\0\0\x64\x86"
            and exe[p+24:p+26] == b"\x0b\x02" and exe[p+92:p+94] == b"\x02\0"
            and all(m in exe for m in (b"WinRust.Minimal.Embedded.4", b"WinRust.Minimal.Window", b"RustExplorer")),
            "Expected the Minimal 4 x64 GUI executable")
    manifest = dict(version=version, upstream_commit=commit, sha256=expected, profile="minimal-4")
    require(payload["manifest.json"] == json.dumps(manifest).encode("utf-8"), "Unexpected manifest")
    require(b"MIT License" in payload["LICENSE-MIT"], "Missing upstream license")
    return {f"WinRust-Minimal-{version}-x64.exe": exe, **payload}


def check_asset(asset, name, raw):
    require(asset["name"] == name and asset["state"] == "uploaded"
            and asset["size"] == len(raw) and asset["uploader"]["login"] == BOT
            and asset["digest"] == "sha256:" + sha256(raw).hexdigest(), "Release asset mismatch")


def publish(recipe):
    version, commit = os.environ["RELEASE_VERSION"], os.environ["PINNED_COMMIT"]
    digest, run = os.environ["EXPECTED_SHA256"], os.environ["GITHUB_RUN_ID"]
    require(re.fullmatch(TAG, version) and re.fullmatch(SHA, commit) and re.fullmatch(HASH, digest)
            and re.fullmatch(r"[1-9][0-9]*", run), "Invalid release inputs")
    payload = files(version, commit, digest)
    tag = "minimal-" + version
    if exists(tag):
        print("Already published", tag)
        return
    require(api("git/ref/heads/main")["object"]["sha"] == recipe, "The build recipe has changed")
    body = f"minimal-4 {version} {commit} {digest} {run}"
    fields = dict(tag_name=tag, target_commitish=recipe, name="WinRust Minimal " + version,
                  body=body, draft=True, prerelease=False, generate_release_notes=False)
    draft = api("releases", "POST", fields=fields)
    number = int(draft["id"])
    path = f"releases/{number}"
    require(number > 0 and draft["draft"] and draft["author"]["login"] == BOT, "Untrusted draft")
    for name, raw in payload.items():
        asset = api(path + "/assets?name=" + urllib.parse.quote(name, safe=""), "POST", binary=raw)
        check_asset(asset, name, raw)
    # Never overwrite a release. A failed upload leaves an unpublished draft.
    current = api(path)
    require(current["draft"] and not current["prerelease"] and current["tag_name"] == tag
            and current["target_commitish"] == recipe and current["body"] == body
            and current["author"]["login"] == BOT and len(current["assets"]) == len(payload)
            and {a["name"] for a in current["assets"]} == set(payload), "Draft metadata changed")
    for asset in current["assets"]:
        check_asset(asset, asset["name"], payload[asset["name"]])
    # Filling an older gap must not displace a newer release on GitHub.
    previous = api("releases/latest", missing=True)
    newest = previous is None or version_key(version) > version_key(previous["tag_name"].removeprefix("minimal-"))
    release = api(path, "PATCH", fields={"draft": False, "make_latest": "true" if newest else "false"})
    require(not release["draft"] and release["tag_name"] == tag and release["body"] == body
            and release["author"]["login"] == BOT and release["target_commitish"] == recipe,
            "Published release metadata mismatch")
    print("Published", tag, digest)


if __name__ == "__main__":
    recipe = os.environ["GITHUB_SHA"]
    require(os.environ["GITHUB_REPOSITORY"] == REPO and os.environ["GITHUB_REF"] == "refs/heads/main"
            and os.environ["GITHUB_EVENT_NAME"] in ("schedule", "push", "workflow_dispatch")
            and re.fullmatch(SHA, recipe), "Unexpected workflow context")
    mode, = sys.argv[1:]
    require(mode in ("plan", "publish"), "Unknown command")
    (plan if mode == "plan" else publish)(recipe)
