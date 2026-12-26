"""Time and integrity tests. No network or write permissions required."""
from datetime import datetime, timedelta, timezone
from hashlib import sha256
from pathlib import Path
import sys
from unittest import TestCase, main
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import maintenance as m


def release(v):
    data = b"MZ" + bytes(1024)
    digest = sha256(data).hexdigest()
    user = {"login": m.BOT, "id": 41898282}
    name = f"WinRust-Minimal-{v}-x64.exe"
    base = f"https://github.com/{m.REPO}/releases"
    asset = dict(state="uploaded", uploader=user, name=name, digest="sha256:" + digest,
                 browser_download_url=f"{base}/download/minimal-{v}/{name}", size=len(data))
    return dict(tag_name="minimal-" + v, draft=False, prerelease=False, published_at="2026-01-01",
                html_url=f"{base}/tag/minimal-{v}", author=user, assets=[asset], target_commitish="b"*40,
                body=f"minimal-4 {v} {'a'*40} {digest} 123"), data


class Audit(TestCase):
    def setUp(self):
        self.now = datetime(2026, 1, 1, tzinfo=timezone.utc)
        self.release, data = release("v0.9.0")
        self.fetch = self.enterContext(patch.object(m, "download", return_value=data))
        self.resolve = self.enterContext(patch.object(m, "resolve", return_value="a"*40))

    def test_quiet_channel(self):
        record = None
        days = []
        for day in range(121):
            value = m.audit(record, self.release, self.now + timedelta(days=day))
            if value:
                days.append(day)
                record = value
        self.assertEqual(days, [0, 28, 56, 84, 112])
        self.assertEqual(self.fetch.call_count, len(days))

    def test_retry_after_missed_checks(self):
        old = m.audit(None, self.release, self.now)
        later = self.now + timedelta(days=35)
        self.assertEqual(m.audit(old, self.release, later)["checked_utc"], later.isoformat())

    def test_new_version_is_checked_immediately(self):
        old = m.audit(None, self.release, self.now)
        self.assertEqual(m.audit(old, release("v0.9.1")[0], self.now)["version"], "v0.9.1")
        self.assertEqual(self.fetch.call_count, 2)

    def test_bad_content_or_source_never_gets_a_receipt(self):
        self.fetch.return_value = b"bad"
        with self.assertRaises(ValueError):
            m.audit(None, self.release, self.now)
        self.resolve.return_value = "b"*40
        with self.assertRaises(ValueError):
            m.audit(None, self.release, self.now)
        self.assertEqual(self.fetch.call_count, 1)

    def test_reject_changed_assets_and_untrusted_hosts(self):
        old = m.audit(None, self.release, self.now)
        self.release["target_commitish"] = "c"*40
        with self.assertRaises(ValueError):
            m.audit(old, self.release, self.now)
        self.release["assets"][0]["browser_download_url"] = "https://example.org"
        with self.assertRaises(ValueError):
            m.audit(None, self.release, self.now)
        self.assertEqual(self.fetch.call_count, 1)


if __name__ == "__main__":
    main()
