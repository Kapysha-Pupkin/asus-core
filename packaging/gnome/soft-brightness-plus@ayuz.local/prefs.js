// SPDX-License-Identifier: GPL-3.0-or-later
import {ExtensionPreferences} from 'resource:///org/gnome/Shell/Extensions/js/extensions/prefs.js';
import Page from './preferencesUi.js';

export default class AyuzPreferences extends ExtensionPreferences {
    fillPreferencesWindow(window) {
        new Page().fillPreferencesWindow(window, this.getSettings());
    }
}
