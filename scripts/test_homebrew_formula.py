"""Run with: python3 -m unittest discover -s scripts"""

import contextlib
import hashlib
import io
import json
import tarfile
import tempfile
import unittest
from pathlib import Path

import homebrew_formula as hf


class FormulaTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.output = self.root / "tap" / "Formula" / "skillshub.rb"
        self.release = {
            "tagName": "v1.8.0",
            "isDraft": False,
            "isPrerelease": False,
            "assets": [],
        }
        for target in hf.TARGETS:
            self.add_archive(target)

    def add_archive(self, target, member="skillshub", mode=0o755):
        path = self.root / hf.archive_name(target)
        content = target.encode()
        info = tarfile.TarInfo(member)
        info.size = len(content)
        info.mode = mode
        with tarfile.open(path, "w:gz") as archive:
            archive.addfile(info, io.BytesIO(content))
        digest = hashlib.sha256(path.read_bytes()).hexdigest()
        assets = [a for a in self.release["assets"] if a["name"] != path.name]
        self.release["assets"] = assets + [{"name": path.name, "digest": f"sha256:{digest}"}]
        return digest

    def run_main(self, tag="v1.8.0"):
        metadata = self.root / "release.json"
        metadata.write_text(json.dumps(self.release))
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = hf.main(
                [
                    "--tag", tag,
                    "--release-json", str(metadata),
                    "--assets-dir", str(self.root),
                    "--output", str(self.output),
                ]
            )
        return code, out.getvalue() + err.getvalue()

    def assert_rejected(self, message, tag="v1.8.0"):
        code, output = self.run_main(tag)
        self.assertEqual(code, 1, output)
        self.assertIn(message, output)
        self.assertFalse(self.output.exists())

    def test_pairs_each_url_with_its_checksum(self):
        code, output = self.run_main()
        self.assertEqual(code, 0, output)
        text = self.output.read_text()
        for target in hf.TARGETS:
            name = hf.archive_name(target)
            digest = hashlib.sha256((self.root / name).read_bytes()).hexdigest()
            self.assertRegex(text, rf'/v1\.8\.0/{name}"\n\s+sha256 "{digest}"')
        self.assertNotIn("@URL", text)
        self.assertNotIn("@SHA", text)
        self.assertEqual(hf.formula_version(text), "1.8.0")

    def test_formula_has_dependencies_completions_and_test(self):
        self.run_main()
        text = self.output.read_text()
        self.assertIn('uses_from_macos "git"', text)
        self.assertIn("depends_on arch: :x86_64", text)
        self.assertIn('generate_completions_from_executable(bin/"skillshub", "completions")', text)
        self.assertIn("skillshub --version", text)

    def test_second_run_is_unchanged(self):
        self.run_main()
        before = self.output.read_bytes()
        code, output = self.run_main()
        self.assertEqual(code, 0)
        self.assertIn("already matches", output)
        self.assertEqual(self.output.read_bytes(), before)

    def test_rejects_missing_targets(self):
        for target in hf.TARGETS:
            with self.subTest(target=target):
                saved = self.release["assets"]
                name = hf.archive_name(target)
                self.release["assets"] = [a for a in saved if a["name"] != name]
                self.assert_rejected(f"has no {name}")
                self.release["assets"] = saved

    def test_rejects_missing_download(self):
        (self.root / hf.archive_name(hf.TARGETS[0])).unlink()
        self.assert_rejected("does not exist")

    def test_rejects_checksum_mismatch(self):
        self.release["assets"][0]["digest"] = "sha256:" + "0" * 64
        self.assert_rejected("but the release lists")

    def test_rejects_release_without_digest(self):
        del self.release["assets"][0]["digest"]
        self.assert_rejected("but the release lists None")

    def test_rejects_unexpected_archive_contents(self):
        self.add_archive(hf.TARGETS[0], member="other")
        self.assert_rejected("must contain only")
        self.add_archive(hf.TARGETS[0], mode=0o644)
        self.assert_rejected("must contain only")

    def test_rejects_unstable_or_mismatched_releases(self):
        self.assert_rejected("not a stable", tag="v1.8.0-rc.1")
        self.assert_rejected("not a stable", tag="1.8.0")
        self.assert_rejected("expected 'v1.8.1'", tag="v1.8.1")
        self.release["isPrerelease"] = True
        self.assert_rejected("published stable release")
        self.release.update(isPrerelease=False, isDraft=True)
        self.assert_rejected("published stable release")

    def test_never_downgrades(self):
        # 1.10.0 is newer than 1.8.0 only when compared as numbers.
        newer = hf.render("1.10.0", {target: "0" * 64 for target in hf.TARGETS})
        self.output.parent.mkdir(parents=True)
        self.output.write_text(newer)
        code, output = self.run_main()
        self.assertEqual(code, 0)
        self.assertIn("left unchanged", output)
        self.assertEqual(self.output.read_text(), newer)

    def test_upgrades_older_formula_and_refreshes_same_version(self):
        self.output.parent.mkdir(parents=True)
        for version in ("1.7.2", "1.8.0"):
            with self.subTest(version=version):
                old = hf.render(version, {target: "0" * 64 for target in hf.TARGETS})
                self.output.write_text(old)
                code, output = self.run_main()
                self.assertEqual(code, 0)
                self.assertIn("Wrote", output)
                self.assertNotIn("0" * 64, self.output.read_text())

    def test_keeps_formula_it_cannot_read(self):
        self.output.parent.mkdir(parents=True)
        self.output.write_text("class Skillshub < Formula\nend\n")
        code, output = self.run_main()
        self.assertEqual(code, 1)
        self.assertIn("cannot read one version", output)
        self.assertEqual(self.output.read_text(), "class Skillshub < Formula\nend\n")


if __name__ == "__main__":
    unittest.main()
