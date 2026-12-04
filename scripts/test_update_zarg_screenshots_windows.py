import tempfile
import unittest
from pathlib import Path
from unittest import mock

import update_zarg_screenshots_windows as windows


class WindowsScreenshotTests(unittest.TestCase):
    def test_create_fixture_passes_password_through_stdin(self):
        with tempfile.TemporaryDirectory() as directory:
            work = Path(directory)
            with mock.patch.object(windows.shared, "run") as run:
                windows.create_encrypted_fixture(work, {"APPDATA": str(work)})
            self.assertEqual((work / "encrypted-fixture.txt").read_text(), "Screenshot fixture\n")
            self.assertIn("--password-stdin", run.call_args.args)
            self.assertIn("data", run.call_args.args)
            self.assertNotIn(run.call_args.kwargs["input"].strip(), run.call_args.args)
            self.assertEqual(run.call_args.kwargs["env"]["APPDATA"], str(work))

    def test_frames_put_main_window_first(self):
        driver = windows.WindowsAccessibility.__new__(windows.WindowsAccessibility)
        driver.process = mock.Mock(pid=123)
        driver.main_handle = None
        driver.desktop = mock.Mock()
        dialog = mock.Mock(handle=2)
        dialog.window_text.return_value = "New archive"
        main = mock.Mock(handle=1)
        main.window_text.return_value = "ZAR Archive Manager"
        invisible_helper = mock.Mock(handle=3)
        invisible_helper.window_text.return_value = ""
        driver.desktop.windows.return_value = [dialog, invisible_helper, main]
        self.assertEqual([node.control for node in driver.frames()], [main, dialog])
        driver.desktop.windows.assert_called_once_with(process=123, visible_only=True)

    def test_walk_skips_native_title_bar_controls(self):
        driver = windows.WindowsAccessibility.__new__(windows.WindowsAccessibility)
        main = mock.Mock()
        main.element_info.control_type = "Window"
        title_bar = mock.Mock()
        title_bar.element_info.control_type = "TitleBar"
        close = mock.Mock()
        close.element_info.control_type = "Button"
        title_bar.children.return_value = [close]
        main.children.return_value = [title_bar]
        self.assertEqual([node.control for node in driver.walk(windows.Node(main))], [main])
        title_bar.children.assert_not_called()

    def test_tab_role_accepts_windows_button(self):
        driver = windows.WindowsAccessibility.__new__(windows.WindowsAccessibility)
        with mock.patch.object(windows.shared.Accessibility, "find", return_value=mock.sentinel.node) as find:
            self.assertIs(driver.find("General", 1, "toggle button"), mock.sentinel.node)
        find.assert_called_once_with("General", 1, None)

    def test_click_falls_back_when_invoke_is_unsupported(self):
        from pywinauto.uia_defines import NoPatternInterfaceError

        class Control:
            click_input = mock.Mock()

            @property
            def iface_invoke(self):
                raise NoPatternInterfaceError()

        driver = windows.WindowsAccessibility.__new__(windows.WindowsAccessibility)
        control = Control()
        with (
            mock.patch.object(driver, "wait", return_value=windows.Node(control)),
            mock.patch.object(windows.time, "sleep"),
        ):
            driver.click("Ask", 1)
        control.click_input.assert_called_once()

    def test_select_combo_retries_when_popup_is_not_visible(self):
        driver = windows.WindowsAccessibility.__new__(windows.WindowsAccessibility)
        frame = mock.Mock()
        combo = mock.Mock()
        combo.get_role_name.return_value = "combo box"
        combo.get_name.return_value = ""
        item = mock.Mock()
        item.get_name.return_value = "Decrypt"
        with (
            mock.patch.object(driver, "frame", return_value=frame),
            mock.patch.object(driver, "walk", side_effect=[[combo], [combo], [combo], [combo, item]]),
            mock.patch.object(driver, "find", return_value=item) as find,
            mock.patch.object(windows.time, "sleep"),
        ):
            driver.select_combo(0, "Decrypt")
        self.assertEqual(combo.control.click_input.call_count, 2)
        find.assert_called_once_with("Decrypt", 1)
        item.control.click_input.assert_called_once()

    def test_tab_click_uses_pointer_input(self):
        driver = windows.WindowsAccessibility.__new__(windows.WindowsAccessibility)
        control = mock.Mock()
        with (
            mock.patch.object(driver, "wait", return_value=windows.Node(control)),
            mock.patch.object(driver, "frame", return_value=windows.Node(mock.Mock())),
            mock.patch.object(windows.time, "sleep"),
        ):
            driver.click("Metadata", frame=1, role="toggle button")
        control.click_input.assert_called_once()
        control.iface_invoke.Invoke.assert_not_called()

    def test_capture_uses_focused_desktop_region(self):
        from PIL import ImageGrab
        import pywinauto

        rectangle = mock.Mock(left=10, top=20, right=510, bottom=320)
        window = mock.Mock(handle=123)
        window.window_text.return_value = "New archive"
        window.rectangle.return_value = rectangle
        image = mock.Mock(width=500, height=300)
        with (
            mock.patch.object(pywinauto, "Desktop") as desktop,
            mock.patch.object(windows.ctypes.windll.user32, "GetForegroundWindow", return_value=123) as foreground,
            mock.patch.object(ImageGrab, "grab", return_value=image) as grab,
            mock.patch.object(windows.time, "sleep"),
        ):
            desktop.return_value.windows.return_value = [window]
            windows.capture_window(None, Path("output"), "new-metadata", "New archive", mock.Mock(pid=42), None)
            window.set_focus.assert_called_once()
            grab.assert_called_once_with(bbox=(10, 20, 510, 320), all_screens=True)
            image.save.assert_called_once_with(Path("output/zarg-new-metadata.png"))
            foreground.return_value = 456
            with self.assertRaisesRegex(RuntimeError, "Could not focus"):
                windows.capture_window(None, Path("output"), "new-metadata", "New archive", mock.Mock(pid=42), None)
            grab.assert_called_once()

    def test_incomplete_capture_preserves_existing_images(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            media = root / "media"
            media.mkdir()
            archive = root / "fixture.zar"
            archive.write_bytes(b"fixture")
            names = {f"zarg-{name}.png" for name in windows.shared.SCREENSHOTS}
            for name in names:
                (media / name).write_bytes(b"old")

            def partial_capture(*args, **kwargs):
                self.assertEqual(kwargs["env"]["APPDATA"], str(Path(args[3]) / "config"))
                (Path(args[4]) / next(iter(names))).write_bytes(b"new")

            with (
                mock.patch.object(windows.sys, "platform", "win32"),
                mock.patch.object(windows.shared, "ARCHIVE", archive),
                mock.patch.object(windows.shutil, "which", return_value="available"),
                mock.patch.object(windows, "create_encrypted_fixture"),
                mock.patch.object(windows.shared, "run", side_effect=partial_capture),
            ):
                with self.assertRaisesRegex(RuntimeError, "Incomplete capture"):
                    windows.main(media)
            self.assertTrue(all((media / name).read_bytes() == b"old" for name in names))
            self.assertEqual(archive.read_bytes(), b"fixture")


if __name__ == "__main__":
    unittest.main()