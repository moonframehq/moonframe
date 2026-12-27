"""What a release keeps to read its crash reports with."""
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import textwrap
import unittest

from plan import PRODUCTS, ROOT, plan


@unittest.skipUnless(sys.platform in ("darwin", "linux") and shutil.which("rustc"), "needs rustc")
class Symbols(unittest.TestCase):
    """A stripped build's crash report, read with the symbols split off it."""
    APP = """
        pub mod crash {{ pub mod trace {{ include!("{trace}"); }} }}
        #[inline(never)]
        fn fails() -> String {{ std::hint::black_box(crash::trace::trace()) }}
        fn main() {{ println!("{{}}", fails()); }}
    """

    def test_a_stripped_builds_report_can_be_read(self):
        trace = (ROOT / "crates/moonframe/src/crash/trace.rs").read_text()
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            # An included file cannot start with module docs.
            (folder / "trace.rs").write_text(re.sub(r"(?m)^//!.*\n", "", trace))
            (folder / "app.rs").write_text(textwrap.dedent(self.APP.format(trace=folder / "trace.rs")))
            subprocess.run(["rustc", "--edition=2024", "-O", "--crate-name=moonframe", "app.rs", "-o", "app"],
                           cwd=folder, check=True)
            target = "test-apple-darwin" if sys.platform == "darwin" else "test-unknown-linux-gnu"
            # Twice, as packaging again without a change does.
            for _ in range(2):
                split = subprocess.run(["bash", ROOT / "scripts/release/split-symbols.sh", "app", target, "symbols"],
                                       cwd=folder, check=True, capture_output=True, text=True)
            report = subprocess.check_output([folder / "stripped/app"], text=True)
            self.assertNotIn("fails", report)
            (folder / "report.txt").write_text(report)
            read = subprocess.check_output([sys.executable, "-B", ROOT / "scripts/release/symbolicate.py",
                                            "report.txt", split.stdout.strip()], cwd=folder, text=True)
        self.assertRegex(read, r"- moonframe(\[\w+\])?::fails")
        self.assertRegex(read, r"- moonframe(\[\w+\])?::main")

    def test_a_change_to_them_runs_these_tests(self):
        for name in ("split-symbols.sh", "symbolicate.py"):
            self.assertTrue(plan([f"scripts/release/{name}"])["planner"], name)
        packaged = plan(["scripts/release/split-symbols.sh"])
        self.assertEqual(packaged["package"], ["linux", "macos", "windows"])
        self.assertEqual({row["app"] for row in packaged["products"]}, set(PRODUCTS))


if __name__ == "__main__":
    unittest.main()
