// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { describe, it, expect } from 'vitest';
import { onboardingGate, permissionsAnswered } from './onboardingGate';

describe('permissionsAnswered', () => {
  it('waits for the microphone prompt and a way to paste', () => {
    expect(permissionsAnswered('not_determined', true, false)).toBe(false);
    expect(permissionsAnswered('authorized', false, false)).toBe(false);
    expect(permissionsAnswered('authorized', true, false)).toBe(true);
    expect(permissionsAnswered('authorized', false, true)).toBe(true);
  });

  it('never traps someone who said no to the microphone', () => {
    expect(permissionsAnswered('denied', false, true)).toBe(true);
    expect(permissionsAnswered('restricted', true, false)).toBe(true);
  });
});

describe('onboardingGate', () => {
  it('on a Mac, holds the tour at the permissions step until it is answered', () => {
    expect(onboardingGate(0, 1, false)).toEqual({ canSkip: false, canAdvance: true });
    expect(onboardingGate(1, 1, false)).toEqual({ canSkip: false, canAdvance: false });
    expect(onboardingGate(1, 1, true)).toEqual({ canSkip: true, canAdvance: true });
    // Past it (eg the app was restarted there), nothing is held back.
    expect(onboardingGate(2, 1, false)).toEqual({ canSkip: true, canAdvance: true });
  });

  it('elsewhere, never holds anything back', () => {
    for (const step of [0, 1, 2]) {
      expect(onboardingGate(step, -1, false)).toEqual({ canSkip: true, canAdvance: true });
    }
  });
});
