// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import type { MicPermissionStatus } from '#lib/composables/useMicPermission.ts';

/**
 * Whether the macOS permissions step has its answers. An answer, not a yes:
 * macOS asks for the microphone only once, and someone who said no must still
 * be able to go on (files can be transcribed without it). For pasting, choosing
 * the clipboard is as good as granting Accessibility.
 */
export function permissionsAnswered(
  mic: MicPermissionStatus,
  accessibilityGranted: boolean,
  choseClipboard: boolean
): boolean {
  return mic !== 'not_determined' && (accessibilityGranted || choseClipboard);
}

/**
 * What the welcome tour allows on `step`. `permissionStep` is -1 where there is
 * no such step (everything but macOS). Until it is answered the tour cannot be
 * skipped, and the step itself cannot be passed.
 */
export function onboardingGate(
  step: number,
  permissionStep: number,
  answered: boolean
): { canSkip: boolean; canAdvance: boolean } {
  return {
    canSkip: answered || step > permissionStep,
    canAdvance: answered || step !== permissionStep,
  };
}
