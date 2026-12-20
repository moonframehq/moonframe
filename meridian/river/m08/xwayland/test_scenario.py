"""Guard against accepting ambiguous evidence in the nested run."""
import unittest

from PIL import Image

from .scenario import GREEN, MENU, authority, check_keys, check_menu_click, focused, keep_target, split


class EvidenceTests(unittest.TestCase):
    def test_popup_rejects_replayed_motion_at_press(self):
        trace = ("hover Keep take\n"
                 "menu motion 909.0 344.0 local 48.0 19.0\n"
                 "menu motion 910.0 345.0 local 49.0 20.0\n"
                 "menu press 910.0 345.0 local 49.0 20.0\n"
                 "menu release 910.0 345.0 local 49.0 20.0\n")
        check_menu_click(trace)
        with self.assertRaises(RuntimeError):
            check_menu_click(trace.replace("909.0 344.0", "910.0 345.0"))
        with self.assertRaises(RuntimeError):
            check_menu_click(trace.replace("Keep take", "Discard take"))
        for action in ("motion", "press", "release"):
            drift = trace.replace(f"{action} 910.0 345.0", f"{action} 960.0 370.0")
            with self.assertRaises(RuntimeError):
                check_menu_click(drift)

    def test_menu_rows_follow_rendered_bounds(self):
        image = Image.new("RGB", (1280, 720), GREEN)
        with self.assertRaises(RuntimeError):
            keep_target(image)
        image.paste(MENU, (861, 321, 1071, 417))
        self.assertEqual(keep_target(image), ((875, 345), (875, 393)))
        image.paste(MENU, (861, 317, 1071, 429))
        self.assertEqual(keep_target(image), ((875, 345), (875, 401)))
        image.paste(GREEN, (861, 360, 1071, 429))
        with self.assertRaises(RuntimeError):
            keep_target(image)

    def test_x11_needs_physical_codes_and_keysyms(self):
        trace = "key 40 d\nkey 26 e\nkey 58 m\nkey 32 o\nkey 36 Return\ninput demo\n"
        check_keys(trace)
        for bad in ("input demo\n", trace.replace("40 d", "9 d"), trace.replace("40 d", "40 f")):
            with self.assertRaises(RuntimeError):
                check_keys(bad)

    def test_family_local_cookie(self):
        cookie = bytes(range(16))
        self.assertEqual(authority(b"lab", cookie),
                         b"\x01\x00\x00\x03lab\x00\x010\x00\x12MIT-MAGIC-COOKIE-1\x00\x10" + cookie)

    def test_click_needs_new_focus_and_render(self):
        click = "[10][rs] seat@4.window_interaction, window@7\n"
        render = "render_finish windows=2\n"
        self.assertTrue(focused(click + "focus id=2\n" + render, 2))
        self.assertFalse(focused("focus id=2\n" + click + render, 2))
        self.assertFalse(focused(click + "focus id=1\n" + render, 2))
        self.assertFalse(focused(click + "focus id=2\n", 2))

    def test_proposals_alone_do_not_prove_split(self):
        proposals = "propose id=1 size=640x720\npropose id=2 size=640x720\n"
        native = "update id=1 at=0,0 actual=634x696 clip=640x720\n"
        x11 = "map id=2 at=640,0 actual=640x720 clip=640x720\n"
        self.assertFalse(split(proposals))
        self.assertTrue(split(proposals + native + x11))
        for wrong in ("at=640,0", "actual=640x720", "clip=640x720"):
            self.assertFalse(split(proposals + native + x11.replace(wrong, "missing")))
