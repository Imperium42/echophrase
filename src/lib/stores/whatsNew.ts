// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

/**
 * "What's new" popup: on the first start after an update, the new build shows
 * its own CHANGELOG section once, plus the picture or clip bundled with it
 * (static/whats-new/vX.Y.Z.png or .webm). Everything is bundled, so this makes
 * no network call. The update prompt can't do this: it runs in the OLD build,
 * which doesn't have the new notes or picture.
 */

import { writable } from 'svelte/store';

/** Last version whose notes were shown (or skipped). Per device, like the dev-notes toggle. */
export const WHATS_NEW_SEEN_KEY = 'whats-new-seen-version';

/**
 * The picture and the clip of `version`, served from static/. Missing = not
 * shown. The name holds the version: one fixed name kept showing the v1.5.1
 * clip in the releases after it.
 */
export function whatsNewMedia(version: string): { image: string; video: string } {
  return { image: `/whats-new/v${version}.png`, video: `/whats-new/v${version}.webm` };
}

export const whatsNewOpen = writable(false);
export const whatsNewVersion = writable('');
export const whatsNewNotes = writable('');

function readSeen(): string | null {
  try {
    return localStorage.getItem(WHATS_NEW_SEEN_KEY);
  } catch {
    return null;
  }
}

function markSeen(version: string): void {
  try {
    localStorage.setItem(WHATS_NEW_SEEN_KEY, version);
  } catch {
    // Not persisted: the popup may show again next start, which is harmless.
  }
}

/**
 * Whether to show the popup for `version`. A fresh install (onboarding not done)
 * skips it: everything is new to them. An install from before this feature has
 * no seen version but has finished onboarding, so it does see the popup.
 */
export function shouldShowWhatsNew(
  version: string,
  seen: string | null,
  onboarded: boolean
): boolean {
  if (!version || seen === version) return false;
  return onboarded;
}

/**
 * Notes for this build. Dev builds keep their version number while the work
 * sits in [Unreleased], so dev reads that section first.
 */
async function loadNotes(version: string): Promise<string> {
  // Lazy chunk: the changelog is only loaded when the popup is about to show.
  const [{ default: changelog }, { changelogSection }] = await Promise.all([
    import('virtual:changelog'),
    import('#lib/utils/releaseNotes.ts'),
  ]);
  const unreleased = import.meta.env.DEV ? changelogSection(changelog, 'Unreleased') : '';
  return unreleased || changelogSection(changelog, version);
}

/** Call once the app version is known. Shows the popup at most once per version. */
export async function maybeShowWhatsNew(version: string, onboarded: boolean): Promise<void> {
  const seen = readSeen();
  if (!shouldShowWhatsNew(version, seen, onboarded)) {
    if (version && seen !== version) markSeen(version);
    return;
  }
  markSeen(version);
  const notes = await loadNotes(version);
  if (!notes) return;
  whatsNewVersion.set(version);
  whatsNewNotes.set(notes);
  whatsNewOpen.set(true);
}

export function closeWhatsNew(): void {
  whatsNewOpen.set(false);
}

/** Dev-only: open the popup now, ignoring and not touching the seen version. */
export async function debugShowWhatsNew(version: string): Promise<void> {
  if (!import.meta.env.DEV) return;
  whatsNewVersion.set(version || '?');
  whatsNewNotes.set(await loadNotes(version));
  whatsNewOpen.set(true);
}
