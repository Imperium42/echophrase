// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

/**
 * macOS permission gate, run when recording STARTS. Finding out on release that
 * the transcript cannot be pasted (or that the mic was never asked for, eg after
 * skipping onboarding) is too late. Every call is a no-op elsewhere.
 */
import {
  refreshAccessibilityPermission,
  setExplainedAtPress,
  showAccessibilityModal,
} from '#lib/composables/useAccessibilityPermission.ts';
import {
  ensureMicPermission,
  openMicSystemSettings,
  refreshMicPermissionStatus,
} from '#lib/composables/useMicPermission.ts';

/** `ok`: record. `blocked`: the mic prompt was raised. `mic-denied`: say so. */
export type RecordingGate = 'ok' | 'blocked' | 'mic-denied';

export async function ensureRecordingPermissions(outputModes: string[]): Promise<RecordingGate> {
  const mic = await refreshMicPermissionStatus();
  if (mic === 'not_determined') {
    // Do not record on this press: the key is usually long released by the time
    // the user has answered the system prompt.
    return (await ensureMicPermission()) === 'denied' ? 'mic-denied' : 'blocked';
  }
  if (mic !== 'authorized') {
    void openMicSystemSettings();
    return 'mic-denied';
  }
  // Missing paste permission never blocks: the transcript still lands on the
  // clipboard, and macOS keeps answering "no" after a grant until a restart.
  const pasteMissing =
    outputModes.includes('paste_at_cursor') && !(await refreshAccessibilityPermission());
  if (pasteMissing) showAccessibilityModal.set(true);
  setExplainedAtPress(pasteMissing);
  return 'ok';
}
