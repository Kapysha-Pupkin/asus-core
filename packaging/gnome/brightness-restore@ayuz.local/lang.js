// SPDX-License-Identifier: GPL-3.0-or-later
import GLib from 'gi://GLib';
const russian = GLib.get_language_names().some(name => name.startsWith('ru'));
const messages = {
    'Brightness': 'Яркость',
    'Restore on Startup': 'Сохранять и восстанавливать яркость при входе',
    'Update Interval (seconds)': 'Интервал сохранения (с)',
    'Interval to debounce saving brightness': 'Задержка после изменения яркости',
    'Brightness Level': 'Уровень яркости',
};
export const tr = text => russian ? messages[text] ?? text : text;
