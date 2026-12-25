"""Resolve a published WinRust tag and test the resulting public Minimal build."""
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib
import urllib.request

ROOT = Path(__file__).resolve().parent.parent
UPSTREAM = ROOT / "upstream"
NATIVE = ROOT / "native"
API = "https://api.github.com/repos/HuhDept/WinRust/"
VERSION = r"v(?:0|[1-9][0-9]{0,8})(?:\.(?:0|[1-9][0-9]{0,8})){2}"
COMMIT = r"[0-9a-f]{40}"
TEST = "file_commands_are_hidden_and_address_fills_the_gap"


def need(condition, reason):
    if not condition:
        raise ValueError(reason)


def requested():
    version=os.environ["RELEASE_VERSION"]
    need(re.fullmatch(VERSION,version),"Invalid WinRust tag")
    return version


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        raise ValueError("Unexpected GitHub redirect")


def api(path):
    req = urllib.request.Request(API + path, headers={
        "Accept": "application/vnd.github+json",
        "Authorization": "Bearer " + os.environ["GH_READ"],
        "User-Agent": "WinRust-Minimal-Sync",
    })
    with urllib.request.build_opener(NoRedirect).open(req, timeout=30) as resp:
        need(resp.status == 200 and resp.url == API + path, "Unexpected GitHub reply")
        return json.load(resp)


def resolve(version):
    need(re.fullmatch(VERSION, version), "Invalid release version")
    release = api("releases/tags/" + version)
    need(release["tag_name"] == version and release["draft"] is False
         and release["prerelease"] is False and release["published_at"]
         and release["html_url"] == "https://github.com/HuhDept/WinRust/releases/tag/" + version,
         "Only published stable releases from HuhDept/WinRust are allowed")
    reference = api("git/ref/tags/" + version)
    need(reference["ref"] == "refs/tags/" + version, "Incorrect tag reference")
    obj = reference["object"]
    # Support both lightweight and annotated release tags.
    for _ in range(8):
        commit = obj["sha"]
        need(re.fullmatch(COMMIT, commit), "Malformed upstream object ID")
        if obj["type"] == "commit":
            return commit
        need(obj["type"] == "tag", "Unexpected tag target")
        tag = api("git/tags/" + commit)
        need(tag["sha"] == commit, "Mismatched tag object")
        obj = tag["object"]
    raise ValueError("Too many nested tags")


def checkout():
    commit = os.environ["PINNED_COMMIT"]
    version = os.environ["RELEASE_VERSION"]
    need(re.fullmatch(COMMIT, commit) and version == requested(), "Release request changed")
    actual = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=UPSTREAM, text=True)
    need(actual.strip() == commit, "Checked out the wrong upstream commit")
    package = tomllib.loads((UPSTREAM / "Cargo.toml").read_text("utf-8"))["package"]
    need(package["name"] == "plugin-launcher" and package["version"] == version[1:],
         "Root WinRust package version differs from the release tag")
    return version, commit


def rust_test():
    cmd = ["cargo", "test", "--locked", "--release", "-p", "rust-explorer",
           "--bin", "rust-explorer", TEST, "--", "--test-threads=1", "--color", "never"]
    # The Rust harness returns success even for filters that match zero tests.
    result = subprocess.run(cmd, cwd=UPSTREAM, stdout=subprocess.PIPE,
                            encoding="utf-8", errors="replace", check=False)
    print(result.stdout, flush=True)
    result.check_returncode()
    need(re.search(rf"(?m)^test [\w:]+::{TEST} \.\.\. ok$", result.stdout)
         and "test result: ok. 1 passed; 0 failed;" in result.stdout,
         "The expected toolbar test did not run successfully")


def smoke(exe, expected_hash):
    dist = ROOT / "dist"
    dist.mkdir()
    for profile in ["existing", "after_reset"]:
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            roam = root / "Roaming"
            settings = roam / "WinRust"
            history = roam / "rust-explorer"
            old, new = root / "Старая папка", root / "Новая папка"
            for d in [root / "Local", settings, history, old, new]:
                d.mkdir(parents=True)
            for f in [old / "old.txt", new / "first.txt", new / "second.txt"]:
                f.write_bytes(b"fixture")
            view = "d"
            size = "128"
            if profile == "existing":
                (settings / "folder-compact").touch()
                (settings / "folder-thumbs").touch()
                view = "t16"
                size = "16"
            (settings / "folder-thumb-size.txt").write_text(size, encoding="ascii")
            (history / "folders.txt").write_text(f"1 0\t{view}\t3\t20800\t{old}\n", encoding="utf-8")
            subprocess.run([sys.executable, "-I", "-B", NATIVE / "smoke.py", roam,
                            exe, old, new, old], cwd=NATIVE,
                           env=dict(os.environ, TEST_CASE=profile), check=True, timeout=135)
            record = json.loads((dist / "test.json").read_text("utf-8"))[profile]
            rows = record["runs"]
            need(record["sha256"] == expected_hash and len(rows) == 6
                 and [r["items"] for r in rows] == [1, 1, 2, 2, 1, 1]
                 and len(set(r["width"] for r in rows)) == 2
                 and len(set(r["address_left"] for r in rows)) == 1
                 and all(r["client"] == r["list_bottom"] > 200 and r["view"] == 2
                         and r["header"] is False for r in rows),
                 "Unexpected Minimal window measurements")


def verify():
    version, commit = checkout()
    source = UPSTREAM / "target/release/rust-explorer.exe"
    need(source.is_file() and not source.is_symlink() and 0 < source.stat().st_size <= 64 << 20,
         "Expected a regular release executable")
    before = sha256(source.read_bytes()).hexdigest()
    rust_test()
    smoke(source, before)
    output = ROOT / "checked"
    output.mkdir()
    exe = output / "rust-explorer.exe"
    shutil.copyfile(source, exe)
    need(sha256(exe.read_bytes()).hexdigest() == before, "Executable changed after validation")
    shutil.copyfile(UPSTREAM / "LICENSE-MIT", output / "LICENSE-MIT")
    manifest = dict(version=version, upstream_commit=commit, sha256=before, profile="minimal-4")
    (output / "manifest.json").write_text(json.dumps(manifest), encoding="utf-8")
    print(json.dumps(manifest))


def main():
    mode, = sys.argv[1:]
    if mode == "resolve":
        version = requested()
        commit = resolve(version)
        print("Stable upstream release", version, commit)
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as out:
            print("version=" + version, "commit=" + commit, sep="\n", file=out)
    elif mode == "patch":
        checkout()
        subprocess.run([sys.executable, "-I", "-B", NATIVE / "minimal.py"], cwd=UPSTREAM, check=True)
        subprocess.run([sys.executable, "-I", "-B", ROOT / "local4/patch.py"], cwd=UPSTREAM, check=True)
    elif mode == "verify":
        verify()
    else:
        raise ValueError("Specify resolve, patch or verify")


if __name__ == "__main__":
    main()
