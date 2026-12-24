// SPDX-License-Identifier: GPL-3.0-or-later
import GLib from 'gi://GLib';
import Gio from 'gi://Gio';

// Keep the original cache location across migration.
export const CACHE_DIR = GLib.build_filenamev([GLib.get_user_cache_dir(), 'gclip@usuario.dev']);
export const HISTORY_FILE = GLib.build_filenamev([CACHE_DIR, 'clipboard-history.json']);

export function removeImage(path) {
    if (typeof path !== 'string' || GLib.path_get_dirname(path) !== CACHE_DIR ||
        !/^[0-9]+$/.test(GLib.path_get_basename(path)))
        return;
    const file = Gio.File.new_for_path(path);
    if (file.query_exists(null))
        file.delete(null);
}

export function clearSaved() {
    const file = Gio.File.new_for_path(HISTORY_FILE);
    if (!file.query_exists(null))
        return;
    const [, bytes] = file.load_contents(null);
    const items = JSON.parse(new TextDecoder().decode(bytes));
    for (const item of items) {
        if (item.mimetype?.startsWith('image/'))
            removeImage(item.contents);
    }
    file.replace_contents('[]', null, false, Gio.FileCreateFlags.PRIVATE, null);
}
