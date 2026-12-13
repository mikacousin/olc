# -*- coding: utf-8 -*-
# Open Lighting Console
# Copyright (c) 2026 Mika Cousin <mika.cousin@gmail.com>
#
# This program is free software: you can redistribute it and/or modify
# it under the terms of the GNU General Public License as published by
# the Free Software Foundation, either version 3 of the License, or
# (at your option) any later version.
# This program is distributed in the hope that it will be useful,
# but WITHOUT ANY WARRANTY; without even the implied warranty of
# MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
# GNU General Public License for more details.
# You should have received a copy of the GNU General Public License
# along with this program. If not, see <http://www.gnu.org/licenses/>.
import pathlib
import sys
import threading
import typing
from gettext import gettext as _
from typing import Optional

if typing.TYPE_CHECKING:
    import olc.gtk3.application

import gi

gi.require_version("Gdk", "3.0")
gi.require_version("Gtk", "3.0")
from gi.repository import Gdk, Gio, GLib, GObject, Gtk  # noqa: E402

from olc.core.app import CoreApplication  # noqa: E402
from olc.core.progress import ProgressReporter  # noqa: E402
from olc.files.file_type import FileType  # noqa: E402
from olc.files.import_file import ImportFile  # noqa: E402
from olc.gtk3.channel_time import ChanneltimeTab  # noqa: E402
from olc.gtk3.curve import CurvesTab  # noqa: E402
from olc.gtk3.device_inspector import DeviceInspectorWidget  # noqa: E402
from olc.gtk3.dialog import ConfirmationDialog  # noqa: E402
from olc.gtk3.dialogs.import_dialog import DialogData  # noqa: E402
from olc.gtk3.dmx_outputs import DMXOutputsTab  # noqa: E402
from olc.gtk3.effects import EffectsTab  # noqa: E402
from olc.gtk3.event_bridge import GuiEventBridge  # noqa: E402
from olc.gtk3.fader import FaderTab  # noqa: E402
from olc.gtk3.fixture_library import FixtureLibraryTab  # noqa: E402
from olc.gtk3.group import GroupTab  # noqa: E402
from olc.gtk3.history import HistoryTab  # noqa: E402
from olc.gtk3.independent import IndependentsTab  # noqa: E402
from olc.gtk3.lightshow import GtkLightShow  # noqa: E402
from olc.gtk3.palettes import PalettesTab  # noqa: E402
from olc.gtk3.patch_channels import PatchChannelsTab  # noqa: E402
from olc.gtk3.playbacks import PlaybacksTab  # noqa: E402
from olc.gtk3.progress_bar import TaskProgressDialog  # noqa: E402
from olc.gtk3.sequence import SequenceTab  # noqa: E402
from olc.gtk3.settings import SettingsTab  # noqa: E402
from olc.gtk3.tabs_manager import Tabs  # noqa: E402
from olc.gtk3.track_channels import TrackChannelsTab  # noqa: E402
from olc.gtk3.virtual_console import VirtualConsoleWindow  # noqa: E402
from olc.gtk3.window import Window  # noqa: E402
from olc.show.sequence import Sequence  # noqa: E402


# pylint: disable=too-many-instance-attributes,too-many-public-methods
class _GLibScheduler:
    """GLib main-loop timer scheduler adapter for Core subsystems."""

    def timeout_add(self, interval_ms: int, callback: typing.Callable[[], bool]) -> int:
        return GLib.timeout_add(interval_ms, callback)

    def source_remove(self, handle: typing.Any) -> None:  # noqa: ANN401
        if isinstance(handle, int) and handle > 0:
            source = GLib.MainContext.default().find_source_by_id(handle)
            if source is not None and not source.is_destroyed():
                GLib.source_remove(handle)


class Application(Gtk.Application):
    """Application Class"""

    core: CoreApplication
    version: str
    tabs: Tabs | None
    window: Window | None
    about_window: Gtk.AboutDialog | None
    virtual_console: VirtualConsoleWindow | None
    shortcuts: Gtk.Window | None

    def __init__(self, version: str, *args: object, **kwargs: object) -> None:
        self.version = version
        super().__init__(
            *args,
            application_id="com.github.mikacousin.olc",
            flags=Gio.ApplicationFlags.HANDLES_COMMAND_LINE,
            **kwargs,  # ty: ignore[invalid-argument-type]
        )
        GLib.set_application_name("OpenLightingConsole")
        GLib.set_prgname("olc")

        self.add_main_option(
            "version",
            ord("v"),
            GLib.OptionFlags.NONE,
            GLib.OptionArg.NONE,
            "Show Open Lighting Console version",
            None,
        )

        css_provider_file = Gio.File.new_for_uri(
            "resource://com/github/mikacousin/olc/application.css"
        )
        css_provider = Gtk.CssProvider()
        css_provider.load_from_file(css_provider_file)
        if screen := Gdk.Screen.get_default():
            style_context = Gtk.StyleContext()
            style_context.add_provider_for_screen(
                screen, css_provider, Gtk.STYLE_PROVIDER_PRIORITY_USER
            )

        # Change to dark theme
        if settings := Gtk.Settings.get_default():
            settings.set_property("gtk-application-prefer-dark-theme", True)

        # To store settings
        self.settings = Gio.Settings.new("com.github.mikacousin.olc")

        # For Windows
        self.window = None
        self.about_window = None
        self.virtual_console = None
        self.shortcuts = None

        self.tabs = None

        # Core application and Light show initialization
        app_type = typing.cast("olc.gtk3.application.Application", self)
        lightshow = GtkLightShow()
        self.core = CoreApplication(self.settings, lightshow=lightshow)
        self.core.sneak_controller._scheduler = _GLibScheduler()
        self.core.effects_engine.scheduler = _GLibScheduler()

        # Setup GUI-safe event callbacks from Core via the event bridge
        self.event_bridge = GuiEventBridge(app_type)

    def do_activate(self) -> None:
        app_type = typing.cast("olc.gtk3.application.Application", self)
        # Create Main Window
        self.tabs = Tabs(app_type)
        self.window = Window(app_type, self.tabs)
        self.tabs.window = self.window
        self.window.show_all()
        self.core.lightshow.on_modified_changed = self.window.header.set_title
        # No selected channel on startup
        self.window.live_view.channels_view.flowbox.unselect_all()

        # Maximize window on startup
        self.window.maximize()

        # Add global shortcuts
        # Go
        action = Gio.SimpleAction.new("go", None)
        action.connect(
            "activate",
            lambda *_: self.core.action_registry.execute("playback.go"),
        )
        self.add_action(action)
        self.set_accels_for_action("app.go", ["<Control>g"])
        # Go Back
        action = Gio.SimpleAction.new("go_back", None)
        action.connect(
            "activate",
            lambda *_: self.core.action_registry.execute("playback.go_back"),
        )
        self.add_action(action)
        self.set_accels_for_action("app.go_back", ["<Control>b"])
        # Pause
        action = Gio.SimpleAction.new("pause", None)
        action.connect(
            "activate",
            lambda *_: self.core.action_registry.execute("playback.pause"),
        )
        self.add_action(action)
        self.set_accels_for_action("app.pause", ["<Control>space"])
        # Blackout
        action = Gio.SimpleAction.new("blackout", None)
        action.connect(
            "activate",
            lambda *_: self.core.action_registry.execute("dmx.blackout_all"),
        )
        self.add_action(action)
        self.set_accels_for_action("app.blackout", ["<Shift><Control>b"])
        # Full screen
        action = Gio.SimpleAction.new("fullscreen", None)
        action.connect(
            "activate",
            lambda *_: self.core.action_registry.execute("gui.toggle_fullscreen"),
        )
        self.add_action(action)

        # Open MIDI Inputs/Outputs and initialize OSC controller
        self.core.init_midi()
        self.core.init_osc()

    def do_startup(self) -> None:
        Gtk.Application.do_startup(self)

        # General shortcuts
        self.set_accels_for_action("app.quit", ["<Control>q"])
        self.set_accels_for_action("app.open", ["<Control>o"])
        self.set_accels_for_action("app.import_file", ["<Shift><Control>o"])
        self.set_accels_for_action("app.save", ["<Control>s"])
        self.set_accels_for_action("app.save_as", ["<Shift><Control>s"])
        self.set_accels_for_action("app.patch_channels", ["<Control>p"])
        self.set_accels_for_action("app.fixtures", ["<Shift><Control>p"])
        self.set_accels_for_action("app.dmx_outputs", ["<Control>d"])
        self.set_accels_for_action("app.groups", ["<Shift><Control>g"])
        self.set_accels_for_action("app.palettes", ["<Shift><Control>l"])
        self.set_accels_for_action("app.effects", ["<Alt>e", "<Shift><Control>e"])
        self.set_accels_for_action("app.sequences", ["<Control>t"])
        self.set_accels_for_action("app.faders", ["<Shift><Control>f"])
        self.set_accels_for_action("app.track_channels", ["<Shift><Control>t"])
        self.set_accels_for_action("app.independents", ["<Control>i"])
        self.set_accels_for_action("app.device_inspector", ["<Shift><Control>i"])
        self.set_accels_for_action("app.virtual_console", ["<Shift><Control>c"])
        self.set_accels_for_action("app.history", ["<Shift><Control>h"])
        self.set_accels_for_action("app.tab_close", ["<Control>w"])
        self.set_accels_for_action("app.about", ["F3"])
        self.set_accels_for_action("app.fullscreen", ["F11"])
        self.set_accels_for_action("app.blackout", ["<Shift><Control>b"])
        self.set_accels_for_action("app.undo", ["<Control>z"])
        self.set_accels_for_action("app.redo", ["<Shift><Control>z", "<Control>y"])

    def do_command_line(self, command_line: Gio.ApplicationCommandLine) -> bool:
        Gtk.Application.do_command_line(self, command_line)
        options = command_line.get_options_dict()
        # convert GVariantDict -> GVariant -> dict
        options = options.end().unpack()
        if "version" in options:
            print(f"{self.version}")
            sys.exit()

        # If already running, present the window and conditionally load the file
        if self.core.engine is not None:
            if self.window is not None:
                self.window.present()
            arguments = command_line.get_arguments()
            if len(arguments) > 1:
                filename = arguments[1]
                # Confirmation dialog
                dialog = ConfirmationDialog(
                    _(
                        "A show is already loaded. Do you want to load '{}'?\n"
                        "Unsaved changes will be lost."
                    ).format(pathlib.Path(filename).name),
                    self.window,
                )
                response = dialog.run()
                dialog.destroy()
                if response == Gtk.ResponseType.OK:
                    gfile = command_line.create_file_for_arg(filename)
                    if path := gfile.get_path():
                        self.core.action_registry.execute("show.open", path)
            return False

        self.core.viz_command_dispatch = self._dispatch_on_main_thread
        self.core.init_engine(monitor_port=5555, no_listen=True)

        self.core.start()

        if self.settings.get_boolean("osc"):
            self.core.action_registry.execute("osc.toggle", True)

        # Activate olc
        self.activate()
        arguments = command_line.get_arguments()
        if len(arguments) > 1:
            gfile = command_line.create_file_for_arg(arguments[1])
            if path := gfile.get_path():
                self.core.action_registry.execute("show.open", path)
        self.core.history.clear()
        return False

    @staticmethod
    def _dispatch_on_main_thread(
        fn: typing.Callable[[], dict[str, typing.Any]],
        *,
        timeout: float = 1.5,
        grace_timeout: float = 1.5,
    ) -> dict[str, typing.Any]:
        """Run a CoreApplication viz command on the GTK main thread.

        If the GTK main loop does not start the callback within ``timeout`` s,
        the pending idle callback is cancelled atomically so ``fn`` will never
        execute after the caller has already received an error.
        """
        if threading.current_thread() is threading.main_thread():
            return fn()
        done = threading.Event()
        lock = threading.Lock()
        state = {"started": False, "cancelled": False}
        holder: dict[str, typing.Any] = {}

        def _invoke() -> bool:
            with lock:
                if state["cancelled"]:
                    return False
                state["started"] = True
            try:
                holder["result"] = fn()
            except Exception as err:  # pylint: disable=broad-exception-caught
                holder["result"] = {"ok": False, "error": str(err)}
            finally:
                done.set()
            return False

        source_id = GLib.idle_add(_invoke)
        if not done.wait(timeout=timeout):
            with lock:
                if not state["started"]:
                    state["cancelled"] = True
                    try:
                        GLib.source_remove(source_id)
                    except Exception:  # pylint: disable=broad-exception-caught
                        pass
                    return {"ok": False, "error": "UI busy (command cancelled)"}
            if not done.wait(timeout=grace_timeout):
                return {"ok": False, "error": "Command timed out while executing"}
        return dict(holder.get("result", {"ok": False, "error": "Command failed"}))

    def on_backend_notification(self, title: str, body: str) -> None:
        """Handle notifications triggered by backend (Dmx)."""
        settings = getattr(self, "settings", None)
        if settings is not None and hasattr(settings, "get_boolean"):
            props = getattr(settings, "props", None)
            schema = (
                getattr(props, "settings_schema", None) if props is not None else None
            )
            if (
                schema is None
                or not hasattr(schema, "has_key")
                or schema.has_key("notifications")
            ):
                if not settings.get_boolean("notifications"):
                    return
        notification = Gio.Notification()
        notification.set_title(title)
        notification.set_body(body)
        self.send_notification(None, notification)

    def setup_app_menu(self) -> Gio.MenuModel:
        """Setup application menu

        Returns:
            Gio.Menu
        """
        builder = Gtk.Builder()
        local_menu = (
            pathlib.Path(__file__).resolve().parents[2] / "data" / "app-menu.ui"
        )
        if local_menu.is_file():
            builder.add_from_file(str(local_menu))
        else:
            builder.add_from_resource("/com/github/mikacousin/olc/menus.ui")
        menu = builder.get_object("app-menu")
        assert menu is not None, (
            "Required 'app-menu' object not found in builder resource"
        )
        actions = {
            "new": "_new",
            "open": "_open",
            "save": "_save",
            "save_as": "_saveas",
            "import_file": "_import_file",
            "export_ascii": "_export_ascii",
            "dmx_outputs": "dmx_outputs",
            "patch_channels": "patch_channels",
            "fixtures": "fixtures_cb",
            "curves": "curves",
            "groups": "groups_cb",
            "palettes": "palettes_cb",
            "effects": "effects_cb",
            "playbacks": "playbacks_cb",
            "sequences": "sequences",
            "faders": "faders",
            "track_channels": "track_channels",
            "independents": "independents",
            "device_inspector": "device_inspector_cb",
            "virtual_console": "_virtual_console",
            "settings": "settings_cb",
            "history": "history_cb",
            "tab_close": "tab_close_cb",
            "show-help-overlay": "_shortcuts",
            "about": "_about",
            "undo": "_undo",
            "redo": "_redo",
            "quit": "exit",
        }
        for name, func in actions.items():
            if function := getattr(self, func, None):
                action = Gio.SimpleAction.new(name, None)
                if name in ("undo", "redo"):
                    action.set_enabled(False)
                action.connect("activate", function)
                self.add_action(action)
        return typing.cast(Gio.MenuModel, menu)

    def _undo(self, _action: Gio.SimpleAction, _parameter: GLib.Variant | None) -> None:
        """Undo last action."""
        self.core.action_registry.execute("edit.undo")

    def _redo(self, _action: Gio.SimpleAction, _parameter: GLib.Variant | None) -> None:
        """Redo last undone action."""
        self.core.action_registry.execute("edit.redo")

    def _new(self, _action: Gio.SimpleAction, _parameter: GLib.Variant | None) -> None:
        """New show"""
        self.core.action_registry.execute("show.new")

    def _open(self, _action: Gio.SimpleAction, _parameter: GLib.Variant | None) -> None:
        """create a file chooser dialog to open:
        the arguments are: title of the window, parent_window, action,
        (buttons, response)
        """
        open_dialog = Gtk.FileChooserNative.new(
            _("Open File"),
            self.window,
            Gtk.FileChooserAction.OPEN,
            _("Open"),
            _("Cancel"),
        )

        filter_text = Gtk.FileFilter()
        filter_text.set_name(_("Supported Files"))
        filter_text.add_pattern("*.[Oo][Ll][Cc]")
        filter_text.add_pattern("*.[Mm][Vv][Rr]")
        filter_text.add_pattern("*.[Ee][Ss][Ff]3[Dd]")
        filter_text.add_pattern("*.[Ee][Ss][Ff]2")
        open_dialog.add_filter(filter_text)
        filter_text = Gtk.FileFilter()
        filter_text.set_name(_("OLC Files"))
        filter_text.add_pattern("*.[Oo][Ll][Cc]")
        open_dialog.add_filter(filter_text)
        filter_text = Gtk.FileFilter()
        filter_text.set_name(_("MVR Files"))
        filter_text.add_pattern("*.[Mm][Vv][Rr]")
        open_dialog.add_filter(filter_text)
        filter_text = Gtk.FileFilter()
        filter_text.set_name(_("ETC Eos Files"))
        filter_text.add_pattern("*.[Ee][Ss][Ff]3[Dd]")
        filter_text.add_pattern("*.[Ee][Ss][Ff]2")
        open_dialog.add_filter(filter_text)
        filter_text = Gtk.FileFilter()
        filter_text.set_name(_("All Files"))
        filter_text.add_pattern("*")
        open_dialog.add_filter(filter_text)

        # not only local files can be selected in the file selector
        open_dialog.set_local_only(False)
        # dialog always on top
        open_dialog.set_modal(True)
        # show the dialog
        response = open_dialog.run()

        if response == Gtk.ResponseType.ACCEPT:
            if filename := open_dialog.get_filename():
                self.core.action_registry.execute("show.open", filename)

        # destroy the FileChooserNative
        open_dialog.destroy()

    def _import_file(
        self, _action: Gio.SimpleAction, _parameter: GLib.Variant | None
    ) -> None:
        open_dialog = Gtk.FileChooserNative.new(
            _("Import File"),
            self.window,
            Gtk.FileChooserAction.OPEN,
            _("Open"),
            _("Cancel"),
        )
        filter_text = Gtk.FileFilter()
        filter_text.set_name(_("Supported Files"))
        filter_text.add_pattern("*.[Mm][Vv][Rr]")
        filter_text.add_pattern("*.[Oo][Ll][Cc]")
        filter_text.add_pattern("*.[Aa][Ss][Cc]")
        filter_text.add_pattern("*.[Ee][Ss][Ff]3[Dd]")
        filter_text.add_pattern("*.[Ee][Ss][Ff]2")
        open_dialog.add_filter(filter_text)
        filter_text = Gtk.FileFilter()
        filter_text.set_name(_("MVR Files"))
        filter_text.add_pattern("*.[Mm][Vv][Rr]")
        open_dialog.add_filter(filter_text)
        filter_text = Gtk.FileFilter()
        filter_text.set_name(_("ASCII Files"))
        filter_text.add_pattern("*.[Aa][Ss][Cc]")
        open_dialog.add_filter(filter_text)
        filter_text = Gtk.FileFilter()
        filter_text.set_name(_("ETC Eos Files"))
        filter_text.add_pattern("*.[Ee][Ss][Ff]3[Dd]")
        filter_text.add_pattern("*.[Ee][Ss][Ff]2")
        open_dialog.add_filter(filter_text)
        filter_text = Gtk.FileFilter()
        filter_text.set_name(_("OLC Files"))
        filter_text.add_pattern("*.[Oo][Ll][Cc]")
        open_dialog.add_filter(filter_text)
        filter_text = Gtk.FileFilter()
        filter_text.set_name(_("All Files"))
        filter_text.add_pattern("*")
        open_dialog.add_filter(filter_text)
        open_dialog.set_local_only(False)
        open_dialog.set_modal(True)
        response = open_dialog.run()

        if response == Gtk.ResponseType.ACCEPT:
            filename = open_dialog.get_filename()
            if filename is None:
                open_dialog.destroy()
                return
            extension = pathlib.Path(filename).suffix.lower()
            if extension == ".asc":
                file_type = FileType.ASCII
            elif extension in (".esf3d", ".esf2"):
                file_type = FileType.ESF3D
            elif extension == ".mvr":
                file_type = FileType.MVR
            elif extension == ".olc":
                file_type = FileType.OLC
            else:
                print("Extension non connue")
                open_dialog.destroy()
                return
            gfile = open_dialog.get_file()
            open_dialog.destroy()

            def _parse_preview(reporter: ProgressReporter) -> ImportFile:
                preview = ImportFile(
                    self.core.lightshow,
                    gfile,
                    file_type,
                    window=self.window,
                    midi=self.core.midi,
                    settings=self.settings,
                    tabs=self.tabs,
                    importation=True,
                )
                if file_type is FileType.MVR:
                    # Skip 3D scenery during preview; decode only after user confirms
                    preview.actions["mvr_include_scenery"] = False
                preview.actions["progress"] = reporter
                try:
                    preview.parse_sync(auto_import=False)
                finally:
                    preview.actions.pop("progress", None)
                return preview

            def _on_preview_ready(imported: ImportFile) -> None:
                if self.window is None:
                    return
                if file_type is FileType.MVR:
                    imported.actions["mvr_include_scenery"] = True
                dialog = DialogData(
                    self.window,
                    imported.data.data,
                    imported.actions,
                    app=self,
                    imported=imported,
                )
                dlg_response = dialog.run()
                dialog.destroy()
                if dlg_response != Gtk.ResponseType.OK:
                    return
                selected_actions = dict(imported.actions)

                def _parse_final(reporter: ProgressReporter) -> ImportFile:
                    final_imp = ImportFile(
                        self.core.lightshow,
                        pathlib.Path(filename),
                        file_type,
                        midi=self.core.midi,
                        settings=self.settings,
                        importation=True,
                    )
                    for opt_key in (
                        "use_gdtf_matches",
                        "mvr_include_scenery",
                        "mvr_recenter_xy",
                        "mvr_skip_annotation_layers",
                        "mvr_max_scenery_triangles",
                        "mvr_merge_by_uuid",
                        "mvr_normalize_vw_synthetic_gdtf",
                        "mvr_detect_drapery",
                        "mvr_normalize_drapery_heights",
                        "auto_disable_duplicate_stage",
                    ):
                        if opt_key in selected_actions:
                            final_imp.actions[opt_key] = selected_actions[opt_key]
                    if isinstance(selected_actions.get("gdtf_overrides"), dict):
                        final_imp.actions["gdtf_overrides"] = dict(
                            selected_actions["gdtf_overrides"]
                        )
                    final_imp.actions["progress"] = reporter
                    try:
                        final_imp.parse_sync(auto_import=False)
                    finally:
                        final_imp.actions.pop("progress", None)
                    return final_imp

                def _on_final_ready(final_imp: ImportFile) -> None:
                    selected_actions["_preparsed_import"] = final_imp
                    self.core.action_registry.execute(
                        "show.import", filename, selected_actions
                    )
                    if file_type is FileType.MVR:
                        mvr_summary = getattr(
                            self.core, "last_mvr_summary", None
                        ) or final_imp.data.data.get("mvr_summary")
                        if isinstance(mvr_summary, dict):
                            self._show_mvr_import_summary(mvr_summary)

                self._run_with_progress(
                    title=_("Importing File"),
                    initial_message=_("Importing {name}…").format(
                        name=pathlib.Path(filename).name
                    ),
                    worker=_parse_final,
                    on_done=_on_final_ready,
                )

            self._run_with_progress(
                title=_("Reading File"),
                initial_message=_("Reading {name}…").format(
                    name=pathlib.Path(filename).name
                ),
                worker=_parse_preview,
                on_done=_on_preview_ready,
            )
        else:
            open_dialog.destroy()

    def _run_with_progress(
        self,
        *,
        title: str,
        initial_message: str,
        worker: typing.Callable[[ProgressReporter], typing.Any],
        on_done: typing.Callable[[typing.Any], None],
    ) -> None:
        """Run a blocking task in a worker thread using the shared TaskProgressBar."""
        task_id = "file.import"
        progress_dlg = TaskProgressDialog(
            self.window, self.core, task_id=task_id, title=title
        )

        def _finish(result: object, err: Exception | None) -> bool:
            progress_dlg.destroy()
            if err is not None:
                err_dlg = Gtk.MessageDialog(
                    transient_for=self.window,
                    modal=True,
                    message_type=Gtk.MessageType.ERROR,
                    buttons=Gtk.ButtonsType.OK,
                    text=title,
                )
                err_dlg.format_secondary_text(str(err))
                err_dlg.run()
                err_dlg.destroy()
            else:
                on_done(result)
            return False

        def _thread_main() -> None:
            result: typing.Any = None
            err: Exception | None = None
            try:
                with self.core.progress.start(
                    task_id, message=initial_message
                ) as reporter:
                    result = worker(reporter)
            except Exception as exc:  # pylint: disable=broad-exception-caught
                err = exc
            GLib.idle_add(_finish, result, err)

        threading.Thread(target=_thread_main, daemon=True).start()

    def _show_mvr_import_summary(self, summary: dict[str, typing.Any]) -> None:
        """Display a concise summary dialog after an MVR import."""
        from olc.files.mvr.parser import (  # pylint: disable=import-outside-toplevel
            format_mvr_summary,
        )

        title, body, has_warnings = format_mvr_summary(summary)
        msg_type = Gtk.MessageType.WARNING if has_warnings else Gtk.MessageType.INFO
        summary_dlg = Gtk.MessageDialog(
            transient_for=self.window,
            modal=True,
            message_type=msg_type,
            buttons=Gtk.ButtonsType.OK,
            text=title,
        )
        summary_dlg.format_secondary_text(body)
        summary_dlg.run()
        summary_dlg.destroy()

    def _export_ascii(
        self, _action: Gio.SimpleAction, _parameter: GLib.Variant | None
    ) -> None:
        dialog = Gtk.FileChooserNative.new(
            _("Export ASCII File"),
            self.window,
            Gtk.FileChooserAction.SAVE,
            _("Export"),
            _("Cancel"),
        )
        dialog.set_do_overwrite_confirmation(True)
        dialog.set_modal(True)
        dialog.set_current_name("Untitled.asc")
        response = dialog.run()

        if response == Gtk.ResponseType.ACCEPT:
            if filename := dialog.get_filename():
                self.core.action_registry.execute("show.export_ascii", filename)
        dialog.destroy()

    def _save(
        self, _action: Gio.SimpleAction | None, _parameter: GLib.Variant | None
    ) -> None:
        """Save"""
        if self.core.lightshow.file_path:
            self.core.action_registry.execute("show.save")
        else:
            self._saveas(_action, _parameter)

    def _saveas(
        self, _action: Gio.SimpleAction | None, _parameter: GLib.Variant | None
    ) -> None:
        """Save as"""
        save_dialog = Gtk.FileChooserNative.new(
            _("Save file"),
            self.window,
            Gtk.FileChooserAction.SAVE,
            _("Save"),
            _("Cancel"),
        )
        # the dialog will present a confirmation dialog if the user types a file name
        # that already exists
        save_dialog.set_do_overwrite_confirmation(True)
        # dialog always on top of the main window
        save_dialog.set_modal(True)
        # if file has already been saved
        if self.core.lightshow.file is not None:
            try:
                # set self.core.lightshow.file as the current filename for the file
                # chooser
                save_dialog.set_file(self.core.lightshow.file)
            except GObject.GError as e:
                print(f"Error: {e}")
        else:
            save_dialog.set_current_name("Untitled.olc")
        # show the dialog
        response = save_dialog.run()

        # if response is "ACCEPT" (the button "Save" has been clicked)
        if response == Gtk.ResponseType.ACCEPT:
            if filename := save_dialog.get_filename():
                self.core.action_registry.execute("show.save", filename)
        # destroy the FileChooserNative
        save_dialog.destroy()

    def dmx_outputs(
        self, _action: Gio.SimpleAction | None, _parameter: GLib.Variant | None
    ) -> None:
        """Create DMX Outputs Tab."""
        self.core.action_registry.execute("gui.tab_open", "dmx_outputs")

    def open_dmx_outputs(self) -> None:
        """Open DMX Outputs tab UI."""
        if self.tabs:
            self.tabs.open("dmx_outputs", DMXOutputsTab, "DMX Outputs", self)

    def patch_channels(
        self, _action: Gio.SimpleAction | None, _parameter: GLib.Variant | None
    ) -> None:
        """Create Patch Channels Tab"""
        self.core.action_registry.execute("gui.tab_open", "patch_channels")

    def open_patch_channels(self) -> None:
        """Open Patch Channels tab UI."""
        if self.tabs:
            self.tabs.open("patch_channels", PatchChannelsTab, "Patch Channels", self)

    def track_channels(
        self, _action: Gio.SimpleAction | None, _parameter: GLib.Variant | None
    ) -> None:
        """Create Track Channels Tab"""
        self.core.action_registry.execute("gui.tab_open", "track_channels")

    def open_track_channels(self) -> None:
        """Open Track Channels tab UI."""
        if self.tabs:
            self.tabs.open("track_channels", TrackChannelsTab, "Track Channels", self)

    def groups_cb(
        self, _action: Gio.SimpleAction | None, _parameter: GLib.Variant | None
    ) -> None:
        """Create Groups Tab"""
        self.core.action_registry.execute("gui.tab_open", "groups")

    def open_groups(self) -> None:
        """Open Groups tab UI."""
        if self.tabs:
            self.tabs.open("groups", GroupTab, "Groups", self)

    def palettes_cb(
        self, _action: Gio.SimpleAction | None, _parameter: GLib.Variant | None
    ) -> None:
        """Create Palettes Tab"""
        self.core.action_registry.execute("gui.tab_open", "palettes")

    def open_palettes(self) -> None:
        """Open Palettes tab UI."""
        if self.tabs:
            self.tabs.open("palettes", PalettesTab, _("Palettes"), self)

    def effects_cb(
        self, _action: Gio.SimpleAction | None, _parameter: GLib.Variant | None
    ) -> None:
        """Create Effects Tab"""
        self.core.action_registry.execute("gui.tab_open", "effects")

    def open_effects(self) -> None:
        """Open Effects tab UI."""
        if self.tabs:
            self.tabs.open("effects", EffectsTab, _("Effects"), self)

    def playbacks_cb(
        self, _action: Gio.SimpleAction | None, _parameter: GLib.Variant | None
    ) -> None:
        """Create Playbacks Overview Tab."""
        self.core.action_registry.execute("gui.tab_open", "playbacks")

    def open_playbacks(self) -> None:
        """Open Playbacks Overview tab UI."""
        if self.tabs:
            self.tabs.open("playbacks", PlaybacksTab, _("Playbacks"), self)

    def sequences(
        self, _action: Gio.SimpleAction | None, _parameter: GLib.Variant | None
    ) -> None:
        """Create Sequences Tab"""
        self.core.action_registry.execute("gui.tab_open", "sequences")

    def open_sequences(self) -> None:
        """Open Sequences tab UI."""
        if self.tabs:
            self.tabs.open("sequences", SequenceTab, "Sequences", self)

    def channeltime(self, sequence: Sequence, step: int) -> None:
        """Create Channel Time Tab

        Args:
            sequence: Sequence
            step: Position in sequence
        """
        if self.tabs:
            self.tabs.open(
                "channel_time",
                ChanneltimeTab,
                "Channel Time",
                sequence,
                step,
                self,
            )

    def curves(
        self, _action: Gio.SimpleAction | None, _parameter: GLib.Variant | None
    ) -> None:
        """Create Curves Edition Tab"""
        self.core.action_registry.execute("gui.tab_open", "curves")

    def open_curves(self) -> None:
        """Open Curves tab UI."""
        if self.tabs:
            self.tabs.open(
                "curves",
                CurvesTab,
                "Curves",
                self.core.lightshow,
                self.tabs,
                self.window,
                self.settings,
            )

    def faders(
        self, _action: Gio.SimpleAction | None, _parameter: GLib.Variant | None
    ) -> None:
        """Create Faders Tab"""
        self.core.action_registry.execute("gui.tab_open", "faders")

    def open_faders(self) -> None:
        """Open Faders tab UI."""
        if self.tabs:
            self.tabs.open(
                "faders",
                FaderTab,
                "Faders",
                self.core.lightshow,
                self.tabs,
                self.window,
                self.settings,
            )

    def independents(
        self, _action: Gio.SimpleAction | None, _parameter: GLib.Variant | None
    ) -> None:
        """Create Independents Tab"""
        self.core.action_registry.execute("gui.tab_open", "indes")

    def open_independents(self) -> None:
        """Open Independents tab UI."""
        if self.tabs:
            self.tabs.open("indes", IndependentsTab, "Independents", self)

    def device_inspector_cb(
        self, _action: Gio.SimpleAction | None, _parameter: GLib.Variant | None
    ) -> None:
        """Create Device Inspector Tab"""
        self.core.action_registry.execute("gui.tab_open", "device_inspector")

    def open_device_inspector(self) -> None:
        """Open Device Inspector tab UI."""
        if self.tabs:
            self.tabs.open(
                "device_inspector",
                DeviceInspectorWidget,
                _("Device Inspector"),
                self,
            )

    def fixtures_cb(
        self, _action: Gio.SimpleAction | None, _parameter: GLib.Variant | None
    ) -> None:
        """Create Fixtures Library Tab"""
        self.core.action_registry.execute("gui.tab_open", "fixtures")

    def open_fixtures(self) -> None:
        """Open Fixtures Library tab UI."""
        if self.tabs:
            self.tabs.open(
                "fixtures",
                FixtureLibraryTab,
                _("Fixtures"),
                self,
            )

    def _virtual_console(
        self, _action: Gio.SimpleAction | None, _parameter: GLib.Variant | None
    ) -> None:
        """Virtual Console Window"""
        self.core.action_registry.execute("gui.open_virtual_console")

    def open_virtual_console(self) -> None:
        """Open or present Virtual Console window."""
        if not self.virtual_console:
            self.virtual_console = VirtualConsoleWindow(
                typing.cast("olc.gtk3.application.Application", self)
            )
            self.virtual_console.show_all()
            self.add_window(self.virtual_console)
            self.event_bridge.sync_virtual_console()
        else:
            self.virtual_console.present()

    def settings_cb(
        self, _action: Gio.SimpleAction | None, _parameter: GLib.Variant | None
    ) -> None:
        """Settings"""
        self.core.action_registry.execute("gui.tab_open", "settings")

    def open_settings(self) -> None:
        """Open Settings tab UI."""
        if self.tabs:
            self.tabs.open("settings", SettingsTab, "Settings", self)

    def history_cb(
        self, _action: Gio.SimpleAction | None, _parameter: GLib.Variant | None
    ) -> None:
        """History"""
        self.core.action_registry.execute("gui.tab_open", "history")

    def open_history(self) -> None:
        """Open History tab UI."""
        if self.tabs:
            self.tabs.open("history", HistoryTab, _("History"), self)

    def tab_close_cb(
        self, _action: Gio.SimpleAction | None, _parameter: GLib.Variant | None
    ) -> None:
        """Close the currently active tab."""
        self.core.tabs.close_active_tab()

    def _shortcuts(
        self, _action: Gio.SimpleAction | None, _parameter: GLib.Variant | None
    ) -> None:
        """Create Shortcuts Window"""
        self.core.action_registry.execute("gui.open_shortcuts")

    def open_shortcuts(self) -> None:
        """Open or present Shortcuts window."""
        builder = Gtk.Builder()
        local_help = (
            pathlib.Path(__file__).resolve().parents[2] / "data" / "help-overlay.ui"
        )
        if local_help.is_file():
            builder.add_from_file(str(local_help))
        else:
            builder.add_from_resource("/com/github/mikacousin/olc/gtk/help-overlay.ui")
        self.shortcuts = typing.cast(Gtk.Window, builder.get_object("help_overlay"))
        if self.shortcuts:
            if self.window:
                self.shortcuts.set_transient_for(self.window)
            self.shortcuts.show()

    def _about(
        self, _action: Gio.SimpleAction | None, _parameter: GLib.Variant | None
    ) -> None:
        """Setup about dialog
        @param action as Gio.SimpleAction
        @param param as GLib.Variant
        """
        self.core.action_registry.execute("gui.open_about")

    def open_about(self) -> None:
        """Open or present About dialog."""
        if not self.about_window:
            builder = Gtk.Builder()
            builder.add_from_resource("/com/github/mikacousin/olc/AboutDialog.ui")
            self.about_window = typing.cast(
                Gtk.AboutDialog, builder.get_object("about_dialog")
            )
            if self.about_window:
                if self.window:
                    self.about_window.set_transient_for(self.window)
                self.about_window.connect("response", self._about_response)
                self.about_window.show()
        else:
            self.about_window.present()

    def _about_response(self, dialog: Gtk.Dialog, _response: int) -> None:
        """Destroy about dialog when closed

        Args:
            dialog: Gtk.Dialog
            _response: int
        """
        dialog.destroy()
        self.about_window = None

    def exit(
        self, _action: Gio.SimpleAction, _parameter: GLib.Variant | None
    ) -> Optional[bool]:
        """Exit application

        Returns:
            True to not propagate signal
        """
        if self.core.lightshow.modified and self.window is not None:
            dialog = DialogQuit(self.window)
            response = dialog.run()
            dialog.destroy()
            if response == Gtk.ResponseType.CANCEL:
                return True
            if response == 1:
                self._save(None, None)
        self.core.action_registry.execute("playback.stop")
        self.core.stop()
        self.quit()
        return False


class DialogQuit(Gtk.Dialog):
    """Ask user if he try to quit with an unsaved file"""

    def __init__(self, parent: Gtk.ApplicationWindow) -> None:
        super().__init__(title=_("Save file ?"), transient_for=parent)
        self.add_buttons(
            _("Save"),
            1,
            _("Cancel"),
            Gtk.ResponseType.CANCEL,
            _("Don't Save"),
            Gtk.ResponseType.OK,
        )
        self.set_default_size(150, 100)
        box = self.get_content_area()
        label = Gtk.Label(label=_("Save changes before closing ?"))
        box.add(label)
        label = Gtk.Label(label=_("Your changes will be lost if you don't save them."))
        box.add(label)
        self.show_all()
