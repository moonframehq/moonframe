"""Tool results and model handoffs in a real TUI with scripted Responses."""

import json
import unittest

from test_session import answer, tool
from test_terminal import TerminalDriver


class ToolSwitch(TerminalDriver):
    def test_switch_after_panel_and_return_after_a_second_tool(self):
        first = tool("panel", id="task", title="Orbit", rows=[dict(kind="text", text="Tulip")])
        second = tool("panel", sequence=2, id="task", title="Orbit", rows=[dict(kind="text", text="Iris")])
        with self.chat(first, answer("READY"), answer("RECALLED"), second, answer("UPDATED"),
                       answer("RETURNED")) as requests:
            self.keys("plan", "Enter")
            self.expect("READY", "Tulip", "Ask Lumen")
            self.keys("recall", "C-k")
            self.expect("gpt-demo-review")
            self.keys("Down", "Enter", "Enter")
            self.expect("RECALLED", "Ask Lumen")
            self.keys("replace", "Enter")
            self.expect("UPDATED", "Iris", "Ask Lumen")
            self.keys("/model fast", "Enter")
            self.expect("›   gpt-demo-fast")
            self.keys("Enter", "both", "Enter")
            self.expect("RETURNED", "Ask Lumen")
            fast, review = "gpt-demo-fast", "gpt-demo-review"
            self.assertEqual([r["model"] for r in requests], [fast, fast, review, review, review, fast])
            self.assertEqual(requests[2]["input"], requests[3]["input"][:len(requests[2]["input"])])
            items = requests[-1]["input"]
            calls = [i for i in items if i.get("type") == "function_call"]
            outputs = [i for i in items if i.get("type") == "function_call_output"]
            ids = [call["call_id"] for call in calls]
            self.assertEqual(ids, [item["call_id"] for item in outputs])
            self.assertEqual(len(set(ids)), 2)
            self.assertFalse({"call_1", "call_2"}.intersection(ids))
            self.assertEqual([json.loads(i["arguments"])["rows"][0]["text"] for i in calls],
                             ["Tulip", "Iris"])

    def test_failed_switch_keeps_original_tool_history(self):
        with self.chat(tool("read_file", path="seed"), answer("READY"), 404,
                       answer("RECOVERED"), workspace=True) as requests:
            (self.workspace / "seed").write_text("test contents")
            self.keys("read", "Enter")
            self.expect("READY", "Ask Lumen")
            self.keys("/model review", "Enter")
            self.expect("gpt-demo-review")
            self.keys("Enter", "follow up", "Enter")
            self.expect("Model unavailable", "Ctrl+R")
            self.keys("C-r", "C-k", "fast", "Enter", "Enter")
            self.expect("RECOVERED", "Ask Lumen")
            original = requests[1]["input"]
            self.assertEqual(requests[-1]["input"][:len(original)], original)
            self.assertEqual(requests[-1]["model"], "gpt-demo-fast")
            self.assertEqual(requests[-1]["input"][-1]["content"][0]["text"], "follow up")
            self.assertNotEqual(requests[2]["input"][1]["call_id"], original[1]["call_id"])

    def test_workspace_operations_explain_refusals_and_preserve_files(self):
        calls = [
            tool("list_files", path="."),
            tool("read_file", sequence=2, path="seed"),
            tool("search", sequence=3, path="seed", query="rose"),
            tool("write_file", sequence=4, path="note", content="tulip"),
            tool("write_file", sequence=5, path="note", content="replacement"),
            tool("read_file", sequence=6, path="../outside"),
            tool("read_file", sequence=7, path="missing"),
        ]
        # Moonkit can continue a short answer after multiple tool calls.
        done = "The file operations are complete. I checked the existing note and left its original contents in place. DONE"
        with self.chat(*calls, answer(done), workspace=True, allow_create=True) as requests:
            (self.workspace / "seed").write_text("rose")
            (self.home / "outside").write_text("private marker")
            self.keys("run", "Enter")
            frame = self.expect("DONE", "Ask Lumen", "✓ write_file  note",
                                "! write_file  note · File already exists",
                                "../outside · Permission denied", "missing · Path not found")
            self.assertNotIn("rose", frame)
            self.assertNotIn("private marker", str(requests))
            self.assertEqual((self.workspace / "note").read_text(), "tulip")
            results = [json.loads(r["input"][-1]["output"]) for r in requests[1:]]
            self.assertEqual(results[0]["result"]["names"], ["seed"])
            self.assertEqual(results[1]["result"], "rose")
            self.assertEqual(results[2]["result"]["matches"], [{"line": 1, "text": "rose"}])
            self.assertEqual(results[3]["result"]["created"], "note")
            self.assertTrue(all("error" in result for result in results[4:]))

    def test_disabled_write_stays_disabled(self):
        with self.chat(tool("write_file", path="note", content="test"), answer("DENIED"),
                       workspace=True) as requests:
            self.keys("try", "Enter")
            self.expect("Read only", "Tool disabled", "DENIED")
            self.assertFalse((self.workspace / "note").exists())
            self.assertNotIn("write_file", [t["name"] for t in requests[0]["tools"]])


if __name__ == "__main__":
    unittest.main()
