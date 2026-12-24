#!/usr/bin/env python3
"""Tests for prefetch-bundler-tools.py. Temp folders only, the downloads are faked."""

import contextlib
import dataclasses
import hashlib
import importlib.util
import io
import os
import pathlib
import shutil
import sys
import tempfile
import unittest
import unittest.mock
import zipfile

MODULE_PATH = pathlib.Path(__file__).resolve().parent / "prefetch-bundler-tools.py"
spec = importlib.util.spec_from_file_location("prefetch_bundler_tools", MODULE_PATH)
prefetch = importlib.util.module_from_spec(spec)
assert spec.loader is not None
sys.modules[spec.name] = prefetch  # dataclasses look the module up while the class is built
spec.loader.exec_module(prefetch)

LOCKFILE = (pathlib.Path(__file__).resolve().parent.parent / "frontend" / "pnpm-lock.yaml").read_text(
    encoding="utf-8"
)


def zip_bytes(files):
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w") as archive:
        for name, data in files.items():
            archive.writestr(name, data)
    return buffer.getvalue()


def no_sleep(_seconds):
    pass


class FakeServer:
    """Serves `responses[url]`: bytes, or a list of bytes/exceptions taken one per request."""

    def __init__(self, responses):
        self.responses = {url: list(r) if isinstance(r, list) else [r] for url, r in responses.items()}
        self.requests = []

    def get(self, url):
        self.requests.append(url)
        queue = self.responses[url]
        item = queue.pop(0) if len(queue) > 1 else queue[0]
        if isinstance(item, Exception):
            raise item
        return item


def quietly(function, *args, **kwargs):
    with contextlib.redirect_stdout(io.StringIO()):
        return function(*args, **kwargs)


class LockedVersionTests(unittest.TestCase):
    def test_reads_the_single_locked_version(self):
        text = "packages:\n\n  '@tauri-apps/cli-linux-x64-gnu@2.12.4':\n    x\n\n  '@tauri-apps/cli@2.12.4':\n    y\n"
        self.assertEqual(prefetch.locked_cli_version(text), "2.12.4")

    def test_refuses_no_or_several_versions(self):
        with self.assertRaises(ValueError):
            prefetch.locked_cli_version("packages:\n")
        with self.assertRaises(ValueError):
            prefetch.locked_cli_version("  '@tauri-apps/cli@2.12.4':\n  '@tauri-apps/cli@2.13.0':\n")

    def test_reads_this_repositorys_lockfile(self):
        self.assertRegex(prefetch.locked_cli_version(LOCKFILE), r"^2\.\d+\.\d+$")


class VersionCheckTests(unittest.TestCase):
    """A Renovate CLI bump must be visible on its PR without failing it (#458)."""

    def setUp(self):
        self.dir = pathlib.Path(tempfile.mkdtemp())
        self.addCleanup(lambda: shutil.rmtree(self.dir, ignore_errors=True))
        self.summary = self.dir / "summary.md"

    def check(self, locked, environ):
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            warned = prefetch.warn_version_mismatch(locked, environ)
        return warned, out.getvalue()

    def test_the_matching_version_warns_nothing(self):
        self.assertIsNone(prefetch.version_mismatch(prefetch.TAURI_CLI_VERSION))
        warned, out = self.check(prefetch.TAURI_CLI_VERSION, {"GITHUB_STEP_SUMMARY": str(self.summary)})
        self.assertFalse(warned)
        self.assertNotIn("::warning", out)
        self.assertFalse(self.summary.exists())

    def test_another_version_is_an_annotation_and_a_summary_line(self):
        warned, out = self.check("9.9.9", {"GITHUB_STEP_SUMMARY": str(self.summary)})
        self.assertTrue(warned)
        self.assertTrue(out.startswith("::warning "), out)
        self.assertIn("@tauri-apps/cli 9.9.9", out)
        self.assertIn(prefetch.TAURI_CLI_VERSION, out)
        summary = self.summary.read_text(encoding="utf-8")
        self.assertEqual(summary.count("\n"), 1)
        self.assertIn("9.9.9", summary)
        self.assertIn("TAURI_CLI_VERSION", summary)

    def test_without_a_job_summary_it_only_prints(self):
        warned, out = self.check("9.9.9", {})
        self.assertTrue(warned)
        self.assertIn("::warning", out)

    def test_check_version_never_fails(self):
        original = prefetch.TAURI_CLI_VERSION
        self.addCleanup(setattr, prefetch, "TAURI_CLI_VERSION", original)
        prefetch.TAURI_CLI_VERSION = "0.0.0"
        out = io.StringIO()
        # In CI, keep the real job summary free of this test's warning.
        environ = {"GITHUB_STEP_SUMMARY": str(self.summary)}
        with contextlib.redirect_stdout(out), unittest.mock.patch.dict(os.environ, environ):
            self.assertEqual(prefetch.main(["--check-version"]), 0)
        self.assertIn("::warning", out.getvalue())
        self.assertIn("0.0.0", self.summary.read_text(encoding="utf-8"))


class ToolsDirTests(unittest.TestCase):
    def test_windows_uses_local_app_data(self):
        root = prefetch.tools_dir("win32", {"LOCALAPPDATA": "C:/Users/me/AppData/Local"}, pathlib.Path("/h"))
        self.assertEqual(root, pathlib.Path("C:/Users/me/AppData/Local") / "tauri")

    def test_linux_uses_xdg_cache_home_when_absolute(self):
        home = pathlib.Path("/home/me")
        self.assertEqual(prefetch.tools_dir("linux", {}, home), home / ".cache" / "tauri")
        self.assertEqual(prefetch.tools_dir("linux", {"XDG_CACHE_HOME": "/c"}, home), pathlib.Path("/c/tauri"))
        self.assertEqual(prefetch.tools_dir("linux", {"XDG_CACHE_HOME": "rel"}, home), home / ".cache" / "tauri")

    def test_macos_has_none(self):
        self.assertIsNone(prefetch.tools_dir("darwin", {}, pathlib.Path("/h")))
        self.assertEqual(prefetch.tools_for("darwin"), ())


class PrefetchTests(unittest.TestCase):
    def setUp(self):
        self.root = pathlib.Path(tempfile.mkdtemp())
        self.addCleanup(lambda: shutil.rmtree(self.root, ignore_errors=True))

    def test_retries_a_failed_download_and_saves_an_executable(self):
        data = b"apprun"
        tool = prefetch.Tool("AppRun", "u/apprun", "AppRun-x86_64", ("sha256", hashlib.sha256(data).hexdigest()))
        server = FakeServer({"u/apprun": [OSError("HTTP Error 504"), data]})
        self.assertEqual(quietly(prefetch.prefetch, self.root, (tool,), server.get, no_sleep), 0)
        self.assertEqual((self.root / "AppRun-x86_64").read_bytes(), data)
        self.assertTrue((self.root / "AppRun-x86_64").stat().st_mode & 0o100)
        self.assertEqual(server.requests, ["u/apprun", "u/apprun"])

    def test_a_wrong_hash_is_a_failed_attempt(self):
        tool = prefetch.Tool("AppRun", "u/apprun", "AppRun-x86_64", ("sha256", "00" * 32))
        server = FakeServer({"u/apprun": b"tampered"})
        self.assertEqual(quietly(prefetch.prefetch, self.root, (tool,), server.get, no_sleep), 1)
        self.assertEqual(len(server.requests), prefetch.ATTEMPTS)
        self.assertFalse((self.root / "AppRun-x86_64").exists())

    def test_an_optional_tool_that_fails_is_only_a_warning(self):
        tool = prefetch.Tool("plugin", "u/plugin", "plugin.AppImage", None, optional=True)
        server = FakeServer({"u/plugin": OSError("HTTP Error 504")})
        self.assertEqual(quietly(prefetch.prefetch, self.root, (tool,), server.get, no_sleep), 0)

    def test_a_present_tool_is_not_downloaded(self):
        (self.root / "AppRun-x86_64").write_bytes(b"cached")
        tool = prefetch.Tool("AppRun", "u/apprun", "AppRun-x86_64", None)
        server = FakeServer({})
        self.assertEqual(quietly(prefetch.prefetch, self.root, (tool,), server.get, no_sleep), 0)
        self.assertEqual(server.requests, [])

    def test_wix_is_extracted_into_its_folder(self):
        archive = zip_bytes({name: b"x" for name in prefetch.WINDOWS_TOOLS[0].required})
        tool = prefetch.Tool(
            "WiX",
            "u/wix",
            "WixTools-3.14.1",
            ("sha256", hashlib.sha256(archive).hexdigest()),
            kind="zip",
            required=prefetch.WINDOWS_TOOLS[0].required,
        )
        server = FakeServer({"u/wix": archive})
        self.assertEqual(quietly(prefetch.prefetch, self.root, (tool,), server.get, no_sleep), 0)
        self.assertTrue(prefetch.is_present(tool, self.root))
        self.assertEqual(sorted(p.name for p in self.root.iterdir()), ["WixTools-3.14.1"])

    def test_nsis_is_renamed(self):
        nsis = prefetch.WINDOWS_TOOLS[1]
        archive = zip_bytes({f"nsis-3.13/{name}": b"x" for name in nsis.required})
        tool = dataclasses.replace(nsis, url="u/nsis", digest=("sha1", hashlib.sha1(archive).hexdigest()))
        server = FakeServer({"u/nsis": archive})
        self.assertEqual(quietly(prefetch.prefetch, self.root, (tool,), server.get, no_sleep), 0)
        self.assertTrue(prefetch.is_present(tool, self.root))
        self.assertEqual(sorted(p.name for p in self.root.iterdir()), ["NSIS-3.13"])

    def test_the_nsis_plugin_gets_its_folder_below_the_plugins(self):
        plugin = prefetch.WINDOWS_TOOLS[2]
        archive = zip_bytes({name: b"dll" for name in plugin.required})
        tool = dataclasses.replace(plugin, url="u/plugin", digest=("sha256", hashlib.sha256(archive).hexdigest()))
        server = FakeServer({"u/plugin": archive})
        self.assertEqual(quietly(prefetch.prefetch, self.root, (tool,), server.get, no_sleep), 0)
        self.assertTrue(prefetch.is_present(tool, self.root))
        self.assertEqual(sorted(p.name for p in self.root.iterdir()), ["NSIS-plugins"])
        dll = self.root / "NSIS-plugins/nsis_tauri_utils-0.6.1/Plugins/x86-unicode/nsis_tauri_utils.dll"
        self.assertEqual(dll.read_bytes(), b"dll")


if __name__ == "__main__":
    unittest.main()
