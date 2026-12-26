"""scripts/release/gh-api.sh against a `gh` that fails a set number of times."""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

from plan import ROOT

GH = """#!/bin/bash
echo "$*" >>"$DIR/calls"
if (( $(wc -l <"$DIR/calls") <= FAILURES )); then echo half; echo "gh: $ERROR" >&2; exit 1; fi
printf '%s' "$ANSWER"
"""


class GhApi(unittest.TestCase):
    def run_api(self, failures, error="Server Error (HTTP 502)", answer="one\ntwo\n"):
        with tempfile.TemporaryDirectory() as directory:
            for name, text in (("gh", GH), ("sleep", '#!/bin/bash\necho "$1" >>"$DIR/sleeps"\n')):
                stub = Path(directory, name)
                stub.write_text(text)
                stub.chmod(0o755)
            env = {**os.environ, "PATH": f"{directory}:{os.environ['PATH']}", "DIR": directory,
                   "FAILURES": str(failures), "ERROR": error, "ANSWER": answer}
            result = subprocess.run([ROOT / "scripts/release/gh-api.sh", "--paginate", "a path", "--jq", ".x"],
                                    env=env, capture_output=True, text=True)
            calls = Path(directory, "calls").read_text().splitlines()
            self.assertEqual(set(calls), {"api --paginate a path --jq .x"})
            return result.returncode, result.stdout, len(calls)

    def test_an_answer_is_passed_on(self):
        self.assertEqual(self.run_api(0), (0, "one\ntwo\n", 1))
        self.assertEqual(self.run_api(0, answer=""), (0, "", 1))

    def test_a_server_error_is_tried_again_and_leaves_no_partial_answer(self):
        self.assertEqual(self.run_api(1), (0, "one\ntwo\n", 2))
        self.assertEqual(self.run_api(3, error="connection reset by peer"), (0, "one\ntwo\n", 4))

    def test_it_gives_up(self):
        self.assertEqual(self.run_api(9), (1, "", 4))

    def test_a_refusal_is_final(self):
        self.assertEqual(self.run_api(9, error="Not Found (HTTP 404)"), (1, "", 1))

    def test_workflow_reads_go_through_it(self):
        for name in ("ci", "release-products", "release-product"):
            # `publish` checks nothing out, so it has no script to call.
            text = (ROOT / f".github/workflows/{name}.yml").read_text().split("\n  publish:\n")[0]
            self.assertNotIn("gh api ", text, name)


if __name__ == "__main__":
    unittest.main()
