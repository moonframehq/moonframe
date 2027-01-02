"""Ensure both hosted platforms exercise the independent Lumen workspace."""
import os
import runpy
import sys
import unittest
from unittest.mock import patch

from plan import ROOT


class Standalone(unittest.TestCase):
    def test_product_commands(self):
        for platform in ("linux", "darwin"):
            with self.subTest(platform=platform), patch.object(sys, "platform", platform), \
                    patch.object(sys, "argv", ["product.py", "lumen", "test"]), \
                    patch.dict(os.environ, CARGO_TARGET_DIR="target"), patch("subprocess.run") as run:
                runpy.run_path(str(ROOT / "scripts/ci/product.py"), run_name="__main__")
                commands = [call.args[0] for call in run.call_args_list]
                self.assertTrue(any(cmd[1].startswith("+nightly-") and cmd[2:] == ("fmt", "--all", "--check")
                                    for cmd in commands))
                self.assertIn(("cargo", "clippy", "--locked", "--all-targets", "--all-features",
                               "--", "-D", "warnings"), commands)
                self.assertIn(("cargo", "test", "--locked", "--all-features"), commands)
                self.assertIn(("cargo", "build", "--locked", "--all-features", "--bins"), commands)
                self.assertIn((sys.executable, "-B", "-m", "unittest", "discover", "-s", "bench"), commands)
                self.assertEqual(os.environ["LM_TEST_BIN_DIR"], os.path.join("target", "debug"))
