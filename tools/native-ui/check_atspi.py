"""Read and operate the sample menu on an isolated Linux accessibility bus."""
import argparse
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time


def exercise(binary):
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib
    subprocess.run(["gdbus", "call", "--session", "--dest", "org.a11y.Bus", "--object-path",
                    "/org/a11y/bus", "--method", "org.freedesktop.DBus.Properties.Set",
                    "org.a11y.Status", "IsEnabled", "<true>"], check=True)
    Atspi.init()
    desktop = Atspi.get_desktop(0)
    context = GLib.MainContext.default()

    def walk(parent):
        for i in range(parent.get_child_count()):
            child = parent.get_child_at_index(i)
            if child is not None:
                yield child
                yield from walk(child)

    with subprocess.Popen([binary]) as client:
        def wait_for(test, label):
            until = time.monotonic() + 30
            while time.monotonic() < until:
                if client.poll() is not None:
                    raise RuntimeError(f"menu exited before {label}")
                while context.iteration(False):
                    pass
                result = test()
                if result:
                    return result
                time.sleep(.1)
            raise RuntimeError(f"missing {label} in {[(c.get_role_name(), c.get_name()) for c in walk(desktop)]}")

        def find(name):
            return wait_for(lambda: next((c for c in walk(desktop) if c.get_name() == name), None), name)

        try:
            box = find("Reduce motion")
            volume = find("Volume")
            if volume.get_role() != Atspi.Role.SLIDER:
                volume = wait_for(lambda: next((c for c in walk(desktop) if c.get_role() == Atspi.Role.SLIDER
                                               and c.get_name() == "Volume"), None), "volume slider")
            if box.get_role() != Atspi.Role.CHECK_BOX or volume.get_current_value() != 65:
                raise ValueError("incorrect initial controls")
            if not box.do_action(0):
                raise ValueError("checkbox click failed")

            def checked():
                box.clear_cache_single()
                return box.get_state_set().contains(Atspi.StateType.CHECKED)
            wait_for(checked, "checked state")
            if not volume.set_current_value(80):
                raise ValueError("slider action failed")
            wait_for(lambda: volume.get_current_value() == 80, "updated volume")
            if not find("Quit").do_action(0):
                raise ValueError("quit action failed")
            if client.wait(timeout=10):
                raise ValueError("menu failed on exit")
            print("AT-SPI checkbox, slider, state changes and quit passed")
        finally:
            if client.poll() is None:
                client.kill()
            Atspi.exit()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--isolated", action="store_true", help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.isolated:
        exercise(args.binary)
    else:
        with tempfile.TemporaryDirectory() as work:
            env = dict(os.environ, HOME=work, XDG_CONFIG_HOME=work, XDG_RUNTIME_DIR=work,
                       GSETTINGS_BACKEND="memory", XDG_SESSION_TYPE="x11")
            for var in ("WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DISPLAY", "AT_SPI_BUS_ADDRESS",
                        "DBUS_SESSION_BUS_ADDRESS", "NO_AT_BRIDGE"):
                env.pop(var, None)
            subprocess.run(["xvfb-run", "-a", "-s", "-screen 0 1360x860x24 -nolisten tcp",
                            "dbus-run-session", "--", sys.executable, "-B", Path(__file__).resolve(),
                            "--isolated", args.binary.resolve()], env=env, check=True, timeout=120)
