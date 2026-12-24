import St from 'gi://St';
import GLib from 'gi://GLib';
import Gio from 'gi://Gio';
import Meta from 'gi://Meta';
import Clutter from 'gi://Clutter';
import Shell from 'gi://Shell';

import {CACHE_DIR, HISTORY_FILE, clearSaved, removeImage} from './storage.js';

export class ClipboardManager {
    constructor(settings) {
        this._settings = settings;
        this._clipboard = St.Clipboard.get_default();
        this._generation = 0;
        this._history = [];
        this._maxItems = settings.get_int('max-history-items');
        this._lastText = '';
        this._lastImageHash = '';

        this.ready = this._loadHistory();
        this._startMonitoring();
    }

    _ensureDirectories() {
        if (this._cacheReady) return;
        let dir = Gio.File.new_for_path(CACHE_DIR);
        if (!dir.query_exists(null)) {
            dir.make_directory_with_parents(null);
        }
        this._cacheReady = true;
    }

    _startMonitoring() {
        // Usar el sistema de eventos de Meta.Display en lugar de polling
        const metaDisplay = Shell.Global.get().get_display();
        const selection = metaDisplay.get_selection();

        this._selectionOwnerChangedId = selection.connect('owner-changed',
            (selection, selectionType, selectionSource) => {
                // Solo procesar eventos del CLIPBOARD (no PRIMARY)
                if (selectionType === Meta.SelectionType.SELECTION_CLIPBOARD) {
                    // En modo privado no se lee ni se guarda nada
                    if (this._settings.get_boolean('private-mode'))
                        return;

                   console.debug('GClip: Clipboard owner changed, checking content...');
                    const generation = this._generation;
                    this.ready.then(() => {
                        if (this._generation === generation && !this._settings.get_boolean('private-mode'))
                            this._checkClipboard();
                    });
                }
            }
        );

       console.debug('GClip: Started monitoring clipboard with owner-changed event');
    }

    _checkClipboard() {
        const generation = this._generation;
        // Intentar obtener contenido del clipboard con múltiples mimetypes
        const mimetypes = [
            "text/plain;charset=utf-8",
            "text/plain",
            'image/png',
            'image/jpeg',
            'image/jpg',
        ];

        for (let mimetype of mimetypes) {
            this._clipboard.get_content(St.ClipboardType.CLIPBOARD, mimetype, (clipboard, bytes) => {
                if (generation !== this._generation) return;
                if (bytes && bytes.get_size && bytes.get_size() > 0) {
                    const size = bytes.get_size();
                    const data = bytes.get_data();

                    if (mimetype.startsWith('text/')) {
                        // Es texto
                        const text = new TextDecoder().decode(data);
                        if (text && text.trim() && text !== this._lastText) {
                            this._lastText = text;
                            this._addToHistory({
                                favorite: false,
                                mimetype: 'text/plain;charset=utf-8',
                                contents: text
                            });
                        }
                    } else if (mimetype.startsWith('image/')) {
                        // Es imagen
                        const hash = this._hashBytes(data);
                        if (hash !== this._lastImageHash) {
                            this._lastImageHash = hash;
                            this._saveImage(data, mimetype);
                        }
                    }
                }
            });
        }
    }

    _hashBytes(bytes) {
        // Simple hash para detectar imágenes duplicadas
        let hash = 0;
        for (let i = 0; i < Math.min(bytes.length, 1000); i++) {
            hash = ((hash << 5) - hash) + bytes[i];
            hash = hash & hash;
        }
        return hash.toString();
    }

    _saveImage(data, mimetype) {
        this._ensureDirectories();
        const hash = Math.abs(parseInt(this._hashBytes(data)));
        const filepath = GLib.build_filenamev([CACHE_DIR, hash.toString()]);

        let file = Gio.File.new_for_path(filepath);
        file.replace_contents(
            data,
            null,
            false,
            Gio.FileCreateFlags.NONE,
            null
        );

        this._addToHistory({
            favorite: false,
            mimetype: mimetype,
            contents: filepath
        });
    }

    _addToHistory(item) {
        // Solo buscar duplicados entre items no marcados (los marcadores son permanentes)
        const existingIndex = this._history.findIndex(h => !h.favorite && h.contents === item.contents);

        if (existingIndex !== -1) {
            this._history.splice(existingIndex, 1);
        }

        // Agregar al inicio
        this._history.unshift(item);

        // El límite solo aplica a items no marcados
        while (this._history.filter(i => !i.favorite).length > this._maxItems) {
            const idx = [...this._history].reverse().findIndex(i => !i.favorite);
            const realIdx = this._history.length - 1 - idx;
            const removed = this._history.splice(realIdx, 1)[0];
            if (removed.mimetype && removed.mimetype.startsWith('image/')) {
                this._deleteImageFile(removed.contents);
            }
        }

        this._saveHistory();
    }

    addBookmark(index) {
        if (index >= 0 && index < this._history.length) {
            this._history[index].favorite = true;
            this._saveHistory();
        }
    }

    removeBookmark(index) {
        if (index >= 0 && index < this._history.length) {
            this._history[index].favorite = false;
            this._saveHistory();
        }
    }

    _deleteImageFile(path) {
        removeImage(path);
    }

    _saveHistory() {
        this._ensureDirectories();
        let file = Gio.File.new_for_path(HISTORY_FILE);
        file.replace_contents(
            JSON.stringify(this._history, null, 2),
            null,
            false,
            Gio.FileCreateFlags.NONE,
            null
        );
    }

    async _loadHistory() {
        const generation = this._generation;
        try {
            let file = Gio.File.new_for_path(HISTORY_FILE);
            const contents = await new Promise((resolve, reject) => {
                file.load_contents_async(null, (source, result) => {
                    try {
                        resolve(source.load_contents_finish(result)[1]);
                    } catch (error) {
                        reject(error);
                    }
                });
            });
            if (generation !== this._generation) return;
            // Thumbnails check file availability as their rows are rendered.
            const saved = JSON.parse(new TextDecoder().decode(contents));
            if (Array.isArray(saved))
                this._history = saved;
        } catch (error) {
            if (!error.matches?.(Gio.IOErrorEnum, Gio.IOErrorEnum.NOT_FOUND))
                console.debug('GClip: could not load history');
        }
    }

    getHistory() {
        return this._history;
    }

    async copyToClipboard(item) {
        const generation = this._generation;
        if (item.mimetype === 'text/plain;charset=utf-8') {
            this._clipboard.set_text(St.ClipboardType.CLIPBOARD, item.contents);
        } else if (item.mimetype && item.mimetype.startsWith('image/')) {
            let file = Gio.File.new_for_path(item.contents);
            try {
                let bytes = await new Promise((resolve, reject) => {
                    file.load_contents_async(null, (file, res) => {
                        try {
                            let [success, contents] = file.load_contents_finish(res);
                            if (success) {
                                resolve(contents);
                            } else {
                                reject(new Error('Failed to load image'));
                            }
                        } catch (e) {
                            reject(e);
                        }
                    });
                });
                if (generation !== this._generation) return;
                this._clipboard.set_content(St.ClipboardType.CLIPBOARD, item.mimetype, bytes);
            } catch (e) {
                console.debug(`GClip: Error loading image: ${e}`);
            }
        }
    }

    clearHistory(fromPrefs = false) {
        if (!fromPrefs)
            clearSaved();
        this._generation++;
        this._history.length = 0;
        this._lastText = this._lastImageHash = '';
    }

    deleteItem(index) {
        if (index >= 0 && index < this._history.length) {
            const item = this._history[index];
            if (item.mimetype && item.mimetype.startsWith('image/')) {
                this._deleteImageFile(item.contents);
            }
            this._history.splice(index, 1);
            this._saveHistory();
        }
    }

    destroy() {
        this._generation++;
        if (this._selectionOwnerChangedId) {
            const metaDisplay = Shell.Global.get().get_display();
            const selection = metaDisplay.get_selection();
            selection.disconnect(this._selectionOwnerChangedId);
            this._selectionOwnerChangedId = null;
           console.debug('GClip: Stopped monitoring clipboard');
        }
    }
}
