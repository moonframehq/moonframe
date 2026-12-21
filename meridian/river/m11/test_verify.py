"""Synthetic framebuffer and keyboard tests for the two-boot Tasks proof."""

from unittest import TestCase
from unittest.mock import Mock, patch

import verify


def fixture(*selected, count=3):
    image = bytearray(b"\xff" * (720 * verify.boot.STRIDE))

    def paint(x, y, width, color):
        start = y * verify.boot.STRIDE + 3 * x
        image[start:start + width * 3] = color * width

    for index, middle in enumerate((273, 327, 381)[:count]):
        for y in range(middle - 7, middle + 8):
            paint(712, y, 96, b"\x19\x2e\x39")
            if index in selected:
                paint(680, y, 18, b"\x12\x6c\x63")
    return bytes(image)


class Proof(TestCase):
    def test_first_checkbox_and_all_labels_required(self):
        self.assertTrue(verify.checklist(fixture(0), True))
        self.assertTrue(verify.checklist(fixture(), False))
        self.assertFalse(verify.checklist(fixture(0), False))
        self.assertFalse(verify.checklist(fixture(1), True))
        self.assertFalse(verify.checklist(fixture(0, 2), True))
        self.assertFalse(verify.checklist(fixture(0, count=2), True))

    def test_match_ignores_small_color_drift_but_requires_restored_state(self):
        done = verify.rows(fixture(0))
        fading = done.replace(b"\x12\x6c\x63", b"\x13\x6c\x63")
        self.assertTrue(verify.matches_rows(done, fading))
        self.assertFalse(verify.matches_rows(done, verify.rows(fixture())))
        self.assertFalse(verify.matches_rows(done, verify.rows(fixture(0, count=2))))

    @patch("verify.capture")
    def test_restart_checks_completed_and_reopened_views(self, capture):
        proof = verify.TasksProof()
        guest, monitor = Mock(), Mock()
        capture.side_effect = [b"open", b"done", b"restored", b"reopened"]
        proof(guest, monitor, "first", False)
        guest.key.reset_mock()
        proof(guest, monitor, "second", True)
        self.assertEqual(guest.key.call_args_list[0].args,
                         (monitor, "t", "M10 TASKS RESTORED", "M10 TASKS READY"))
        capture.assert_any_call(monitor, "second", "tasks", done=True, matches=b"done")
        capture.assert_any_call(monitor, "second", "reopened", matches=b"open")
        guest.key.assert_called_with(monitor, "esc", "M10 TASKS CLOSED")
