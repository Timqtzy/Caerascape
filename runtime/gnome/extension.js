import Clutter from 'gi://Clutter';
import Cogl from 'gi://Cogl';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import St from 'gi://St';
import GDesktopEnums from 'gi://GDesktopEnums';
import Meta from 'gi://Meta';
import * as Workspace from 'resource:///org/gnome/shell/ui/workspace.js';
import * as WorkspaceAnimation from 'resource:///org/gnome/shell/ui/workspaceAnimation.js';
import {Extension, InjectionManager} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

const WIDTH = 1920;
const HEIGHT = 1080;
const FRAME = WIDTH * HEIGHT * 4;

export default class Caerascape extends Extension {
    enable() {
        this._path = GLib.build_filenamev([GLib.get_user_runtime_dir(), 'caerascape-v2.sock']);
        GLib.unlink(this._path);
        this._actors = [];
        this._service = Gio.SocketService.new();
        this._service.add_address(Gio.UnixSocketAddress.new(this._path),
            Gio.SocketType.STREAM, Gio.SocketProtocol.DEFAULT, null);
        this._service.connect('incoming', (_service, connection) => {
            this._stopStream();
            this._connection = connection;
            this._cancel = new Gio.Cancellable();
            const input = Gio.BufferedInputStream.new_sized(connection.get_input_stream(), FRAME);
            this._readFrame(input, connection);
            return true;
        });
        this._workspaces = new Map();
        this._injections = new InjectionManager();
        this._watchBackgrounds(Workspace.WorkspaceBackground.prototype, '_init');
        this._watchBackgrounds(WorkspaceAnimation.WorkspaceBackground.prototype, '_createBackground');
        this._service.start();
        this._monitorSignal = Main.layoutManager.connect('monitors-changed', () => this._clear());
    }

    // GNOME constructs fresh backgrounds for Activities and for workspace
    // switches. Keep the shell actors so their rounded corners and stacking
    // follow the overview transition. Only swap the in-memory background.
    _watchBackgrounds(prototype, method) {
        const extension = this;
        this._injections.overrideMethod(prototype, method, original => function (...args) {
            const result = original.apply(this, args);
            extension._trackWorkspace(this);
            return result;
        });
    }

    _trackWorkspace(workspace) {
        const manager = workspace._bgManager;
        if (!manager || this._workspaces.has(workspace))
            return;
        const entry = {manager};
        const update = () => {
            // GNOME can replace the actor when the system background changes.
            entry.content = manager.backgroundActor.content;
            entry.original = entry.content.background;
            if (this._preview)
                entry.content.set_background(this._preview);
        };
        entry.changed = manager.connect('changed', update);
        entry.destroy = workspace.connect('destroy', () => {
            manager.disconnect(entry.changed);
            this._workspaces.delete(workspace);
        });
        this._workspaces.set(workspace, entry);
        if (this._image && !this._preview)
            this._preview = this._makePreview();
        update();
    }

    _makePreview() {
        const background = Meta.Background.new(global.display);
        background.set_texture(this._image.get_texture(), GDesktopEnums.BackgroundStyle.ZOOM, null);
        return background;
    }

    _syncPreview(image) {
        this._image = image;
        if (!this._workspaces.size) {
            this._preview = null;
            return;
        }
        if (this._preview) {
            this._preview.set_texture(image.get_texture(), GDesktopEnums.BackgroundStyle.ZOOM, null);
        } else {
            this._preview = this._makePreview();
            for (const {content} of this._workspaces.values())
                content.set_background(this._preview);
        }
    }

    _readFrame(input, connection) {
        // fill_async may return just part of a frame. Never block the shell on the player.
        input.fill_async(-1, GLib.PRIORITY_DEFAULT, this._cancel, (stream, result) => {
            if (connection !== this._connection)
                return;
            try {
                if (stream.fill_finish(result) <= 0) {
                    this._stopStream();
                    return;
                }
                if (stream.get_available() === FRAME)
                    this._present(stream.read_bytes(FRAME, null));
                this._readFrame(stream, connection);
            } catch (error) {
                console.error(error);
                this._stopStream();
            }
        });
    }

    _present(bytes) {
        const context = global.stage.get_context().get_backend().get_cogl_context();
        const image = new St.ImageContent({preferred_width: WIDTH, preferred_height: HEIGHT});
        image.set_bytes(context, bytes, Cogl.PixelFormat.BGRA_8888, WIDTH, HEIGHT, WIDTH * 4);
        if (this._actors.length === 0) {
            for (const {x, y, width, height} of Main.layoutManager.monitors) {
                const clip = new Clutter.Actor({x, y, width, height, clip_to_allocation: true});
                const scale = Math.max(width / WIDTH, height / HEIGHT);
                const surface = new Clutter.Actor({
                    x: (width - WIDTH * scale) / 2, y: (height - HEIGHT * scale) / 2,
                    width: WIDTH * scale, height: HEIGHT * scale, reactive: false,
                });
                clip.add_child(surface);
                Main.layoutManager._backgroundGroup.add_child(clip);
                this._actors.push({clip, surface});
            }
        }
        for (const {surface} of this._actors)
            surface.content = image;
        this._syncPreview(image);
    }

    _clear() {
        for (const {content, original} of this._workspaces.values()) {
            if (this._preview && content.background === this._preview)
                content.set_background(original);
        }
        this._image = null;
        this._preview = null;
        for (const {clip} of this._actors)
            clip.destroy();
        this._actors = [];
    }

    _stopStream() {
        this._cancel?.cancel();
        this._connection?.close(null);
        this._connection = null;
        this._cancel = null;
        this._clear();
    }

    disable() {
        Main.layoutManager.disconnect(this._monitorSignal);
        this._service.stop();
        this._service.close();
        this._service = null;
        this._stopStream();
        this._injections.clear();
        this._injections = null;
        for (const [workspace, entry] of this._workspaces) {
            workspace.disconnect(entry.destroy);
            entry.manager.disconnect(entry.changed);
        }
        this._workspaces.clear();
        GLib.unlink(this._path);
    }
}
