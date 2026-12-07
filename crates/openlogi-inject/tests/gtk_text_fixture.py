"""Exercise the Linux Type Text integration test on an isolated display."""

import os
from pathlib import Path
import subprocess
import sys
import tempfile


def private_desktop(test):
    with tempfile.TemporaryDirectory(prefix="openlogi-text-") as directory:
        root = Path(directory)
        env = {
            "PATH": os.environ["PATH"],
            "LANG": "C.UTF-8",
            "GDK_BACKEND": "x11",
            "GIO_USE_VFS": "local",
            "GSK_RENDERER": "cairo",
            "GSETTINGS_BACKEND": "memory",
            "GTK_A11Y": "atspi",
            "NO_AT_BRIDGE": "0",
        }
        for key in ("XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_RUNTIME_DIR", "XDG_CACHE_HOME"):
            path = root / key
            path.mkdir(mode=0o700)
            env[key] = str(path)
        command = ["dbus-run-session", "--", "xvfb-run", "-a", sys.executable, __file__, test]
        result = subprocess.run([*command, "gtk3"], env=env, timeout=30, check=False)
        if result.returncode:
            return result.returncode
        import gi
        if "4.0" in gi.Repository.get_default().enumerate_versions("Gtk"):
            return subprocess.run([*command, "gtk4"], env=env, timeout=30, check=False).returncode
        return 0


def dispatch(test, mode):
    return subprocess.Popen(
        [test, "--ignored", "--exact", "inject::linux::text::tests::types_into_the_focused_editor"],
        env={**os.environ, "OPENLOGI_PRIVATE_TEXT_FIXTURE": mode},
    )



def editor(test):
    import gi
    gi.require_version("Gtk", "3.0")
    gi.require_version("Gdk", "3.0")
    from gi.repository import Gdk, GLib, Gtk

    window = Gtk.Window()
    field, other = Gtk.Entry(), Gtk.Entry()
    other.set_text("unchanged")
    button = Gtk.Button(label="Non-editable target")
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
    for widget in (field, other, button):
        box.add(widget)
    window.add(box)
    window.show_all()
    clipboard = Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
    clipboard.set_text("clipboard sentinel", -1)

    typed = "Việt 🤖 é\n"
    cases = iter([
        ("unicode", 0, "pre🙂old終", 4, 7, field, "pre🙂" + typed + "終", 4 + len(typed), ()),
        ("unicode", 0, "pre🙂old終", 4, 4, field, "pre🙂" + typed + "old終", 4 + len(typed), ()),
        ("unicode", 0, "pre🙂old終", 4, 4, button, "pre🙂old終", 4, ()),
        ("pair", 5, "abcde", 1, 3, field, "aXYde", 3, ()),
        ("pair", 6, "abcde", 1, 3, field, "aXYde", 3, ()),
        ("over", 6, "abcde", 1, 3, field, "abcde", 3, (1, 3)),
        ("protected", 0, "secret", 1, 3, field, "secret", 3, (1, 3)),
    ])
    success = False

    def next_case():
        nonlocal success
        case = next(cases, None)
        if case is None:
            success = True
            Gtk.main_quit()
            return False
        mode, limit, initial, start, end, focus, expected, caret, selection = case
        window.get_window().focus(Gdk.CURRENT_TIME)
        field.set_visibility(mode != "protected")
        field.set_max_length(0)
        field.set_text(initial)
        field.set_max_length(limit)
        field.select_region(start, end)
        focus.grab_focus()
        if focus is field:
            field.select_region(start, end)
        child = dispatch(test, mode)

        def finished():
            if child.poll() is None:
                return True
            actual = (field.get_text(), field.get_position(), field.get_selection_bounds(), other.get_text(), clipboard.wait_for_text())
            wanted = (expected, caret, selection, "unchanged", "clipboard sentinel")
            if child.returncode or actual != wanted:
                print(f"expected {wanted!r}, got {actual!r}", file=sys.stderr)
                Gtk.main_quit()
            else:
                GLib.idle_add(next_case)
            return False
        GLib.timeout_add(20, finished)
        return False

    GLib.idle_add(next_case)
    GLib.timeout_add_seconds(15, lambda: Gtk.main_quit() or False)
    Gtk.main()
    return 0 if success else 1


def gtk4_masked_entry(test):
    # GTK 4.14 reports the same Text role on these two Gtk.Entry states.
    import gi
    gi.require_version("Gtk", "4.0")
    gi.require_version("Gdk", "4.0")
    from gi.repository import Gdk, GLib, Gtk

    window, field = Gtk.Window(), Gtk.Entry()
    window.set_child(field)
    window.present()
    loop = GLib.MainLoop()
    success = False

    def exercise(masked=False):
        field.set_visibility(not masked)
        field.set_text("abcde")
        field.grab_focus()
        field.select_region(1, 3)
        child = dispatch(test, "pair")

        def finished():
            nonlocal success
            if child.poll() is None:
                return True
            if child.returncode or field.get_text() != ("abcde" if masked else "aXYde"):
                loop.quit()
            elif masked:
                success = True
                loop.quit()
            else:
                GLib.idle_add(exercise, True)
            return False
        GLib.timeout_add(20, finished)
        return False

    def focused():
        window.get_surface().focus(Gdk.CURRENT_TIME)
        if not window.is_active():
            return True
        return exercise()

    GLib.timeout_add(20, focused)
    GLib.timeout_add_seconds(15, lambda: loop.quit() or False)
    loop.run()
    return 0 if success else 1


if __name__ == "__main__":
    if len(sys.argv) == 2:
        sys.exit(private_desktop(sys.argv[1]))
    sys.exit(gtk4_masked_entry(sys.argv[1]) if sys.argv[2] == "gtk4" else editor(sys.argv[1]))
