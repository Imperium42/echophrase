// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

/**
 * Page-level state store
 * Centralized modal/panel visibility management for the main page
 */

import { writable, get } from 'svelte/store';

// Modal visibility states - exported directly for $ prefix usage
export const showSettingsPanel = writable(false);

// Settings panel initial section (for deep-linking to specific section)
export const settingsInitialSection = writable<string | null>(null);

// Settings panel initial search query (opens with the search box pre-filled)
export const settingsInitialSearch = writable<string | null>(null);

// Action functions
export const pageStore = {
  // Getters (for keyboard service)
  getShowSettingsPanel: () => get(showSettingsPanel),

  // Settings panel actions
  openSettings: (section?: string) => {
    if (section) {
      settingsInitialSection.set(section);
    }
    showSettingsPanel.set(true);
  },
  // Open settings filtered by a search query (eg "input"), like the user typed it
  openSettingsWithSearch: (query: string) => {
    settingsInitialSection.set(null);
    settingsInitialSearch.set(query);
    showSettingsPanel.set(true);
  },
  closeSettings: () => {
    showSettingsPanel.set(false);
    settingsInitialSection.set(null);
    settingsInitialSearch.set(null);
  },
  toggleSettings: () => {
    showSettingsPanel.update(v => !v);
    if (!get(showSettingsPanel)) {
      settingsInitialSection.set(null);
      settingsInitialSearch.set(null);
    }
  },

  // Check if any modal is open
  isAnyModalOpen: () => get(showSettingsPanel),
};
