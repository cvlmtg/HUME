"""Tests for the offline steps of scripts/sync-lsp-sources.py."""

import collections
import contextlib
import importlib.util
import io
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(SCRIPTS))
import sync_common  # noqa: E402

_spec = importlib.util.spec_from_file_location("sync_lsp_sources", SCRIPTS / "sync-lsp-sources.py")
sync = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(sync)

NPM_SOURCE = ['((kind . npm) (version . "1") (packages "x@1") (bin . "x"))']


class WriteRequirementsCheck(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        root = Path(self.tmp.name)
        self.sources = root / "sources"
        self.out = root / "requirements"
        with contextlib.redirect_stderr(io.StringIO()):
            sync_common.write_named_files(
                self.sources, lambda name: f";;; {name}\n", {"a-ls": NPM_SOURCE, "b-ls": NPM_SOURCE}
            )
            sync.write_requirements(self.sources, self.out, check=False)

    def tearDown(self):
        self.tmp.cleanup()

    def check(self):
        sync.write_requirements(self.sources, self.out, check=True)

    def test_the_written_files_pass(self):
        self.check()

    def test_a_missing_file_fails(self):
        (self.out / "a-ls.scm").unlink()
        with self.assertRaises(SystemExit):
            self.check()

    def test_an_extra_file_fails(self):
        (self.out / "c-ls.scm").write_text("()\n", encoding="utf-8")
        with self.assertRaises(SystemExit):
            self.check()

    def test_a_dotfile_is_ignored(self):
        (self.out / ".DS_Store").write_bytes(b"finder")
        self.check()


def registry_package(name, categories=("LSP",)):
    return {"name": name, "categories": list(categories), "source": {"id": f"pkg:npm/{name}@1"}}


class LspPackages(unittest.TestCase):
    REGISTRY = [registry_package("taplo"), registry_package("prettier", categories=("Formatter",))]
    EXTRA = {"llsp": registry_package("llsp")}

    def test_the_index_holds_registry_lsp_packages_and_extra_packages(self):
        index = sync.lsp_packages(self.REGISTRY, self.EXTRA, seeded={"taplo", "llsp"})
        self.assertEqual(sorted(index), ["llsp", "taplo"])
        self.assertIs(index["llsp"], self.EXTRA["llsp"])

    def test_an_extra_package_the_registry_also_carries_fails(self):
        with self.assertRaises(SystemExit):
            sync.lsp_packages(self.REGISTRY, {"taplo": registry_package("taplo")}, seeded={"taplo"})

    def test_an_extra_package_with_no_registration_fails(self):
        with self.assertRaises(SystemExit):
            sync.lsp_packages(self.REGISTRY, self.EXTRA, seeded={"taplo"})


class ExtraPackageRecords(unittest.TestCase):
    """The llsp entry resolves through the github builder like a Mason package."""

    RELEASE = "https://github.com/victorzhuk/llsp/releases/download/v0.3.1/"
    SHA256SUMS = {
        "llsp-aarch64-apple-darwin.tar.gz": "01ff12b9a8edc163083910373217bb53f4e64871f3fa62363f0f8b3027f324a3",
        "llsp-x86_64-apple-darwin.tar.gz": "31e4c8785de337b10a333be48cfed4b90b7fed782b9c0fdc4ab5ecd7b9ca4b52",
        "llsp-x86_64-unknown-linux-musl.tar.gz": "7b7c50b41f41565edbe752d252cccd8f020ecc3d6fe0bba1a5b2aa831af7d4cb",
        "llsp-x86_64-pc-windows-msvc.zip": "a5ddcc45f593720d53ecfc63904dec990646e638d726bc23d29b06a27e13d305",
    }

    def test_llsp_has_a_download_for_every_target(self):
        cache = {self.RELEASE + f: f"sha256:{h}" for f, h in self.SHA256SUMS.items()}
        reports = {
            "unresolved_targets": [],
            "unsupported_format": [],
            "download_failures": [],
            "no_usable_targets": [],
            "format_census": collections.Counter(),
            "missing_platform": collections.Counter(),
        }
        with contextlib.redirect_stderr(io.StringIO()):
            record = sync.build_github_record("llsp", sync.EXTRA_PACKAGES["llsp"], "llsp", reports, cache)

        def row(target, archive, binary):
            return (target, archive, f"sha256:{self.SHA256SUMS[archive]}", binary)

        self.assertEqual(
            record,
            {
                "kind": "github",
                "version": "v0.3.1",
                "repo": "victorzhuk/llsp",
                "targets": [
                    row("darwin-arm64", "llsp-aarch64-apple-darwin.tar.gz", "llsp-aarch64-apple-darwin/llsp"),
                    row("darwin-x64", "llsp-x86_64-apple-darwin.tar.gz", "llsp-x86_64-apple-darwin/llsp"),
                    row(
                        "linux-x64",
                        "llsp-x86_64-unknown-linux-musl.tar.gz",
                        "llsp-x86_64-unknown-linux-musl/llsp",
                    ),
                    row(
                        "windows-x64",
                        "llsp-x86_64-pc-windows-msvc.zip",
                        "llsp-x86_64-pc-windows-msvc/llsp.exe",
                    ),
                ],
            },
        )


if __name__ == "__main__":
    unittest.main()
