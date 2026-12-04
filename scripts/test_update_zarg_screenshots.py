import tempfile
import unittest
import io
from pathlib import Path
import socket
from unittest import mock

from PIL import Image

import update_zarg_screenshots as screenshots


class ScreenshotTests(unittest.TestCase):
    def test_missing_python_dependency_reports_interpreter(self):
        with mock.patch.object(
            screenshots.importlib, "import_module", side_effect=ImportError("No module named gi")
        ):
            with self.assertRaisesRegex(RuntimeError, "Missing Python screenshot dependency.*No module named gi"):
                screenshots.check_python_dependencies(atspi=True)

    def test_unresponsive_process_is_killed_after_termination_timeout(self):
        process = mock.Mock(pid=123)
        process.poll.return_value = None
        process.wait.side_effect = [screenshots.subprocess.TimeoutExpired("daemon", 10), 0]
        with mock.patch.object(screenshots.sys, "stderr", new_callable=io.StringIO) as error:
            screenshots.stop_process(process)
        process.terminate.assert_called_once()
        process.kill.assert_called_once()
        self.assertEqual(process.wait.call_count, 2)
        self.assertIn("Forcibly stopping process 123", error.getvalue())

    def test_isolated_environment_does_not_inherit_desktop_or_password_store(self):
        host = {
            "DISPLAY": ":0",
            "WAYLAND_DISPLAY": "host",
            "XAUTHORITY": "/host/auth",
            "DBUS_SESSION_BUS_ADDRESS": "host-bus",
            "AT_SPI_BUS_ADDRESS": "host-accessibility-bus",
            "GNOME_KEYRING_CONTROL": "/host/keyring",
            "SSH_AUTH_SOCK": "/host/agent",
        }
        with mock.patch.dict(screenshots.os.environ, host, clear=True):
            env = screenshots.isolated_environment(Path("/private/home"), Path("/private/runtime"))
        for key in ("DISPLAY", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS", "AT_SPI_BUS_ADDRESS",
                    "GNOME_KEYRING_CONTROL", "SSH_AUTH_SOCK"):
            self.assertNotIn(key, env)
        self.assertEqual(env["WAYLAND_DISPLAY"], "wayland-test")
        self.assertEqual(env["XDG_RUNTIME_DIR"], "/private/runtime")
        self.assertEqual(env["HOME"], "/private/home")
        self.assertEqual(env["GSETTINGS_BACKEND"], "memory")

    def test_workspace_binaries_take_precedence_with_path_fallback(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            workspace_bin = root / "target" / "debug"
            fallback_bin = root / "fallback"
            workspace_bin.mkdir(parents=True)
            fallback_bin.mkdir()
            for path in (workspace_bin / "zarg", fallback_bin / "zarg", fallback_bin / "zarc"):
                path.touch(mode=0o755)
            with (
                mock.patch.object(screenshots, "ROOT", root),
                mock.patch.dict(screenshots.os.environ, {"PATH": str(fallback_bin)}, clear=True),
            ):
                env = screenshots.isolated_environment(root, root)
                self.assertEqual(screenshots.shutil.which("zarg", path=env["PATH"]),
                                 str(workspace_bin / "zarg"))
                self.assertEqual(screenshots.shutil.which("zarc", path=env["PATH"]),
                                 str(fallback_bin / "zarc"))

    def test_missing_accessible_windows_suggests_workspace_build(self):
        driver = screenshots.Accessibility.__new__(screenshots.Accessibility)
        with (
            mock.patch.object(driver, "frames", return_value=[]),
            mock.patch.object(driver, "wait", side_effect=RuntimeError("Timed out")),
        ):
            with self.assertRaisesRegex(RuntimeError, "no AT-SPI windows.*cargo build"):
                driver.find("New")

    def test_wayland_check_validates_capture_and_stops_server(self):
        server = mock.Mock()
        server.poll.return_value = None
        bus = mock.Mock()
        bus.poll.return_value = None

        def capture(*args, **kwargs):
            Image.new("RGB", (1280, 800)).save(kwargs["cwd"] / "wayland-screenshot-test.png")

        def start_bus(env):
            self.assertNotIn("DBUS_SESSION_BUS_ADDRESS", env)
            env["DBUS_SESSION_BUS_ADDRESS"] = "unix:path=/private/bus"
            return bus

        with (
            mock.patch.object(screenshots.sys, "platform", "linux"),
            mock.patch.object(screenshots.shutil, "which", return_value="/available"),
            mock.patch.object(screenshots, "start_session_bus", side_effect=start_bus),
            mock.patch.object(screenshots, "enable_atspi") as enable_atspi,
            mock.patch.object(screenshots, "start_weston", return_value=server) as start,
            mock.patch.object(screenshots, "run", side_effect=capture),
        ):
            screenshots.check_wayland()
        env = start.call_args.args[2]
        self.assertEqual(env["WAYLAND_DISPLAY"], "wayland-test")
        self.assertEqual(env["DBUS_SESSION_BUS_ADDRESS"], "unix:path=/private/bus")
        enable_atspi.assert_called_once_with(env)
        server.terminate.assert_called_once()
        server.wait.assert_called_once()
        bus.terminate.assert_called_once()
        bus.wait.assert_called_once()

    def test_wayland_check_stops_server_on_capture_failure(self):
        server = mock.Mock()
        server.poll.return_value = None
        bus = mock.Mock()
        bus.poll.return_value = None
        with (
            mock.patch.object(screenshots.sys, "platform", "linux"),
            mock.patch.object(screenshots.shutil, "which", return_value="/available"),
            mock.patch.object(screenshots, "start_session_bus", return_value=bus),
            mock.patch.object(screenshots, "enable_atspi"),
            mock.patch.object(screenshots, "start_weston", return_value=server),
            mock.patch.object(screenshots, "run", side_effect=OSError("capture failed")),
        ):
            with self.assertRaisesRegex(OSError, "capture failed"):
                screenshots.check_wayland()
        server.terminate.assert_called_once()
        server.wait.assert_called_once()
        bus.terminate.assert_called_once()
        bus.wait.assert_called_once()

    def test_wayland_check_stops_bus_when_atspi_setup_fails(self):
        bus = mock.Mock()
        bus.poll.return_value = None
        with (
            mock.patch.object(screenshots.sys, "platform", "linux"),
            mock.patch.object(screenshots.shutil, "which", return_value="/available"),
            mock.patch.object(screenshots, "start_session_bus", return_value=bus),
            mock.patch.object(screenshots, "enable_atspi", side_effect=OSError("AT-SPI failed")),
            mock.patch.object(screenshots, "start_weston") as start,
        ):
            with self.assertRaisesRegex(OSError, "AT-SPI failed"):
                screenshots.check_wayland()
        start.assert_not_called()
        bus.terminate.assert_called_once()
        bus.wait.assert_called_once()

    def test_wayland_check_rejects_wrong_capture_size(self):
        server = mock.Mock()
        server.poll.return_value = None
        bus = mock.Mock()
        bus.poll.return_value = None

        def capture(*args, **kwargs):
            Image.new("RGB", (10, 10)).save(kwargs["cwd"] / "wayland-screenshot-test.png")

        with (
            mock.patch.object(screenshots.sys, "platform", "linux"),
            mock.patch.object(screenshots.shutil, "which", return_value="/available"),
            mock.patch.object(screenshots, "start_session_bus", return_value=bus),
            mock.patch.object(screenshots, "enable_atspi"),
            mock.patch.object(screenshots, "start_weston", return_value=server),
            mock.patch.object(screenshots, "run", side_effect=capture),
        ):
            with self.assertRaisesRegex(RuntimeError, "Unexpected Weston capture size"):
                screenshots.check_wayland()
        server.terminate.assert_called_once()

    def test_weston_start_waits_for_private_socket(self):
        with tempfile.TemporaryDirectory() as directory:
            work = Path(directory)
            server = mock.Mock()
            server.poll.return_value = None
            with socket.socket(socket.AF_UNIX) as listener:
                listener.bind(str(work / "wayland-test"))
                with mock.patch.object(screenshots.subprocess, "Popen", return_value=server) as popen:
                    self.assertIs(screenshots.start_weston(work, work, {}), server)
            command = popen.call_args.args[0]
            self.assertIn("--backend=headless", command)
            self.assertIn("--debug", command)
            server.terminate.assert_not_called()

    def test_private_bus_receives_isolated_environment_before_start(self):
        bus = mock.Mock()
        bus.stdout = io.StringIO("unix:path=/private/bus\n")
        bus.stderr = io.StringIO()
        bus.poll.return_value = None
        launched_env = {}

        def launch_bus(*args, **kwargs):
            launched_env.update(kwargs["env"])
            return bus

        with tempfile.TemporaryDirectory() as home:
            env = {"HOME": home, "XDG_RUNTIME_DIR": "/private/runtime"}
            with (
                mock.patch.object(screenshots.subprocess, "Popen", side_effect=launch_bus) as popen,
                mock.patch.object(screenshots.select, "select", return_value=([bus.stdout], [], [])),
            ):
                self.assertIs(screenshots.start_session_bus(env), bus)
            config = Path(home) / "session-bus.conf"
            self.assertIn(f"--config-file={config}", popen.call_args.args[0])
            contents = config.read_text(encoding="utf-8")
            for destination in ("org.freedesktop.portal.Desktop", "org.freedesktop.secrets",
                                "org.kde.kwalletd5", "org.kde.kwalletd6"):
                self.assertIn(f'<deny send_destination="{destination}"/>', contents)
        self.assertEqual(launched_env["HOME"], home)
        self.assertNotIn("DBUS_SESSION_BUS_ADDRESS", launched_env)
        self.assertEqual(env["DBUS_SESSION_BUS_ADDRESS"], "unix:path=/private/bus")
        bus.terminate.assert_not_called()

    def test_private_bus_timeout_stops_daemon(self):
        bus = mock.Mock()
        bus.stdout = io.StringIO()
        bus.stderr = io.StringIO()
        bus.poll.return_value = None
        with tempfile.TemporaryDirectory() as home:
            with (
                mock.patch.object(screenshots.subprocess, "Popen", return_value=bus),
                mock.patch.object(screenshots.select, "select", return_value=([], [], [])),
            ):
                with self.assertRaisesRegex(RuntimeError, "Timed out"):
                    screenshots.start_session_bus({"HOME": home})
        bus.terminate.assert_called_once()
        bus.wait.assert_called_once()

    def test_enable_atspi_sets_both_status_properties_on_private_bus(self):
        env = {"DBUS_SESSION_BUS_ADDRESS": "unix:path=/private/bus"}
        with mock.patch.object(screenshots, "run") as call:
            screenshots.enable_atspi(env)
        self.assertEqual([item.args[-2:] for item in call.call_args_list],
                         [("IsEnabled", "<true>"), ("ScreenReaderEnabled", "<true>")])
        self.assertTrue(all(item.kwargs["env"] is env for item in call.call_args_list))

    def test_enable_atspi_reports_status_failure(self):
        with mock.patch.object(screenshots, "run", side_effect=OSError("D-Bus failed")):
            with self.assertRaisesRegex(OSError, "D-Bus failed"):
                screenshots.enable_atspi({})

    def test_weston_start_reports_early_exit_without_log(self):
        with tempfile.TemporaryDirectory() as directory:
            server = mock.Mock()
            server.poll.return_value = 1
            server.returncode = 1
            with mock.patch.object(screenshots.subprocess, "Popen", return_value=server):
                with self.assertRaisesRegex(RuntimeError, "Weston did not create its log"):
                    screenshots.start_weston(Path(directory), Path(directory), {})

    def test_inventory_matches_existing_images(self):
        names = {f"zarg-{name}.png" for name in screenshots.SCREENSHOTS}
        self.assertEqual(names, screenshots.check_screenshot_inventory(screenshots.MEDIA))

    def test_inventory_accepts_new_images_but_rejects_unknown_ones(self):
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory)
            for name in screenshots.BASE_SCREENSHOTS:
                (output / f"zarg-{name}.png").touch()
            expected = screenshots.check_screenshot_inventory(output)
            self.assertIn("zarg-new-general.png", expected)
            (output / "zarg-new-general.png").touch()
            self.assertEqual(expected, screenshots.check_screenshot_inventory(output))
            (output / "zarg-unexpected.png").touch()
            with self.assertRaisesRegex(RuntimeError, "zarg-unexpected.png"):
                screenshots.check_screenshot_inventory(output)

    def test_tab_and_action_captures_use_lowercase_suffixes(self):
        driver = mock.Mock()
        capture = mock.Mock()
        screenshots.capture_tabs(driver, capture, "new", "New archive", ("General", "Filters"))
        self.assertEqual(driver.click.call_args_list, [
            mock.call("General", frame=1, role="toggle button"),
            mock.call("Filters", frame=1, role="toggle button"),
        ])
        self.assertEqual(capture.call_args_list, [
            mock.call("new-general", "New archive"),
            mock.call("new-filters", "New archive"),
        ])
        capture.reset_mock()
        screenshots.capture_change_actions(driver, capture)
        self.assertEqual(driver.select_combo.call_args_list, [
            mock.call(0, action) for action in screenshots.CHANGE_ACTIONS
        ])
        self.assertEqual(capture.call_args_list[-1],
                         mock.call("change-commits-change-name-description", "Change commits"))

    def test_select_combo_opens_and_selects_action(self):
        driver = screenshots.Accessibility.__new__(screenshots.Accessibility)
        combo = mock.Mock()
        combo.get_role_name.return_value = "combo box"
        combo.is_action.return_value = True
        combo.do_action.return_value = True
        with (
            mock.patch.object(driver, "frame", return_value=mock.sentinel.frame),
            mock.patch.object(driver, "walk", return_value=[combo]),
            mock.patch.object(driver, "click") as click,
        ):
            driver.select_combo(0, "Decrypt")
        combo.do_action.assert_called_once_with(0)
        click.assert_called_once_with("Decrypt", 1)

    def test_scene_geometry_includes_decorations_and_filters_process(self):
        scene = """\
Layer 5 (pos 0x50000000):
  View 0 (role xdg_toplevel, PID 123, surface ID 4, top-level window 'Extract', 0x123):
    position: (30, 40) -> (530, 340)
  View 1 (role wl_subsurface, PID 123, surface ID 5, sub-surface, 0x456):
    position: (26, 12) -> (534, 344)
  View 2 (role xdg_toplevel, PID 456, surface ID 6, top-level window 'Other', 0x789):
    position: (10, 10) -> (100, 100)
"""
        self.assertEqual(screenshots.parse_scene_windows(scene, 123),
                         {"Extract": (26, 12, 534, 344)})
        with self.assertRaisesRegex(RuntimeError, "outside"):
            screenshots.parse_scene_windows(scene.replace("(530, 340)", "(1400, 340)"), 123)

    def test_capture_rejects_occluded_window(self):
        windows = {"Main": (0, 0, 800, 600), "Dialog": (20, 20, 400, 300)}
        process = mock.Mock(pid=123)
        with (
            mock.patch.object(screenshots.time, "sleep"),
            mock.patch.object(screenshots, "scene_graph", return_value="scene"),
            mock.patch.object(screenshots, "parse_scene_windows", return_value=windows),
            mock.patch.object(screenshots, "run") as capture,
        ):
            with self.assertRaisesRegex(RuntimeError, "covered by"):
                screenshots.capture_window(Path("/tmp"), Path("/tmp"), "test", "Dialog", process, {})
        capture.assert_not_called()

    def test_failed_install_restores_previously_replaced_images(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            media = root / "media"
            staging = root / "staging"
            media.mkdir()
            staging.mkdir()
            for name in ("one.png", "two.png"):
                (media / name).write_bytes(b"old")
                (staging / name).write_bytes(b"new")
            real_replace = screenshots.os.replace

            def replace(source, destination):
                if source == staging / "two.png":
                    raise OSError("simulated failure")
                real_replace(source, destination)

            with mock.patch.object(screenshots, "MEDIA", media), mock.patch.object(
                screenshots.os, "replace", side_effect=replace
            ):
                with self.assertRaisesRegex(OSError, "simulated failure"):
                    screenshots.install_screenshots(staging, ["one.png", "two.png"])
            self.assertEqual((media / "one.png").read_bytes(), b"old")
            self.assertEqual((media / "two.png").read_bytes(), b"old")

    def test_failed_install_removes_new_images(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            media, staging = root / "media", root / "staging"
            media.mkdir()
            staging.mkdir()
            (staging / "new.png").write_bytes(b"new")
            (staging / "existing.png").write_bytes(b"new")
            (media / "existing.png").write_bytes(b"old")
            real_replace = screenshots.os.replace

            def replace(source, destination):
                if source == staging / "existing.png":
                    raise OSError("simulated failure")
                real_replace(source, destination)

            with mock.patch.object(screenshots.os, "replace", side_effect=replace):
                with self.assertRaisesRegex(OSError, "simulated failure"):
                    screenshots.install_screenshots(staging, ["new.png", "existing.png"], media)
            self.assertFalse((media / "new.png").exists())
            self.assertEqual((media / "existing.png").read_bytes(), b"old")

    def test_install_adds_new_images_and_replaces_existing_images(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            media, staging = root / "media", root / "staging"
            media.mkdir()
            staging.mkdir()
            (staging / "new.png").write_bytes(b"new image")
            (staging / "existing.png").write_bytes(b"replacement")
            (media / "existing.png").write_bytes(b"old")
            screenshots.install_screenshots(staging, ["new.png", "existing.png"], media)
            self.assertEqual((media / "new.png").read_bytes(), b"new image")
            self.assertEqual((media / "existing.png").read_bytes(), b"replacement")

    def test_walkthrough_stages_all_images_before_installing(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            media = root / "media"
            media.mkdir()
            archive = root / "archive_with_history.zar"
            archive.write_bytes(b"fixture")
            filenames = {f"zarg-{name}.png" for name in screenshots.SCREENSHOTS}
            for name in filenames:
                (media / name).write_bytes(b"old")

            server = mock.Mock()
            server.poll.return_value = None
            bus = mock.Mock()
            bus.poll.return_value = None

            def automate(*args, **kwargs):
                self.assertEqual(args[2], "--automate")
                work, staging = Path(args[3]), Path(args[4])
                self.assertEqual((work / archive.name).read_bytes(), b"fixture")
                self.assertEqual((work / "broken.zar").read_bytes(), b"\0ixture")
                self.assertNotIn("DISPLAY", kwargs["env"])
                for name in filenames:
                    (staging / name).write_bytes(b"new")

            with (
                mock.patch.object(screenshots, "ARCHIVE", archive),
                mock.patch.object(screenshots.sys, "platform", "linux"),
                mock.patch.dict(screenshots.os.environ, {"DISPLAY": ":host"}),
                mock.patch.object(screenshots.shutil, "which", return_value="/available"),
                mock.patch.object(screenshots, "run", side_effect=automate),
                mock.patch.object(screenshots, "encrypted_fixture"),
                mock.patch.object(screenshots, "start_session_bus", return_value=bus),
                mock.patch.object(screenshots, "enable_atspi"),
                mock.patch.object(screenshots, "start_weston", return_value=server),
            ):
                screenshots.main(media)

            self.assertEqual({name for name in filenames if (media / name).read_bytes() == b"new"}, filenames)
            self.assertEqual(archive.read_bytes(), b"fixture")
            server.terminate.assert_called_once()
            bus.terminate.assert_called_once()

    def test_capture_failure_does_not_replace_images(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            media = root / "media"
            media.mkdir()
            archive = root / "archive_with_history.zar"
            archive.write_bytes(b"fixture")
            filenames = {f"zarg-{name}.png" for name in screenshots.SCREENSHOTS}
            for name in filenames:
                (media / name).write_bytes(b"old")
            server = mock.Mock()
            server.poll.return_value = None
            bus = mock.Mock()
            bus.poll.return_value = None

            with (
                mock.patch.object(screenshots, "ARCHIVE", archive),
                mock.patch.object(screenshots.sys, "platform", "linux"),
                mock.patch.object(screenshots.shutil, "which", return_value="/available"),
                mock.patch.object(screenshots, "run", side_effect=ValueError("wrong window")),
                mock.patch.object(screenshots, "encrypted_fixture"),
                mock.patch.object(screenshots, "start_session_bus", return_value=bus),
                mock.patch.object(screenshots, "enable_atspi"),
                mock.patch.object(screenshots, "start_weston", return_value=server),
            ):
                with self.assertRaisesRegex(ValueError, "wrong window"):
                    screenshots.main(media)

            self.assertTrue(all((media / name).read_bytes() == b"old" for name in filenames))
            server.terminate.assert_called_once()
            bus.terminate.assert_called_once()

    def test_incomplete_capture_does_not_replace_images(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            media = root / "media"
            media.mkdir()
            archive = root / "archive_with_history.zar"
            archive.write_bytes(b"fixture")
            filenames = {f"zarg-{name}.png" for name in screenshots.SCREENSHOTS}
            for name in filenames:
                (media / name).write_bytes(b"old")
            server = mock.Mock()
            server.poll.return_value = None
            bus = mock.Mock()
            bus.poll.return_value = None

            def partial_capture(*args, **kwargs):
                (Path(args[4]) / next(iter(filenames))).write_bytes(b"new")

            with (
                mock.patch.object(screenshots, "ARCHIVE", archive),
                mock.patch.object(screenshots.sys, "platform", "linux"),
                mock.patch.object(screenshots.shutil, "which", return_value="/available"),
                mock.patch.object(screenshots, "run", side_effect=partial_capture),
                mock.patch.object(screenshots, "encrypted_fixture"),
                mock.patch.object(screenshots, "start_session_bus", return_value=bus),
                mock.patch.object(screenshots, "enable_atspi"),
                mock.patch.object(screenshots, "start_weston", return_value=server),
            ):
                with self.assertRaisesRegex(RuntimeError, "Incomplete capture"):
                    screenshots.main(media)
            self.assertTrue(all((media / name).read_bytes() == b"old" for name in filenames))
            server.terminate.assert_called_once()
            bus.terminate.assert_called_once()


if __name__ == "__main__":
    unittest.main()
