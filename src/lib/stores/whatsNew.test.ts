// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { describe, expect, it } from 'vitest';
import { shouldShowWhatsNew, whatsNewMedia } from './whatsNew.ts';

describe('whatsNewMedia', () => {
  it('belongs to one version, so an old one is never shown', () => {
    expect(whatsNewMedia('1.7.0').image).toBe('/whats-new/v1.7.0.png');
    expect(whatsNewMedia('1.7.0').video).toBe('/whats-new/v1.7.0.webm');
  });
});

describe('shouldShowWhatsNew', () => {
  it('shows once per new version for an onboarded user', () => {
    expect(shouldShowWhatsNew('1.4.0', '1.3.3', true)).toBe(true);
    expect(shouldShowWhatsNew('1.4.0', '1.4.0', true)).toBe(false);
  });

  it('shows to installs from before the feature (no seen version)', () => {
    expect(shouldShowWhatsNew('1.4.0', null, true)).toBe(true);
  });

  it('skips fresh installs and an unknown version', () => {
    expect(shouldShowWhatsNew('1.4.0', null, false)).toBe(false);
    expect(shouldShowWhatsNew('', '1.3.3', true)).toBe(false);
  });
});
