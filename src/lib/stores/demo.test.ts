// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { describe, it, expect, vi, beforeEach } from 'vitest';

const platform = vi.hoisted(() => ({ isMac: vi.fn(() => false) }));
vi.mock('#lib/utils/platform.ts', () => platform);

import { demoProvider } from '#lib/stores/demo.ts';

describe('demoProvider', () => {
  beforeEach(() => platform.isMac.mockReset());

  it('shows the CPU on macOS, where Parakeet really runs, never DirectML or CoreML', () => {
    platform.isMac.mockReturnValue(true);
    expect(demoProvider()).toBe('cpu');
  });

  it('shows DirectML elsewhere (Windows recordings)', () => {
    platform.isMac.mockReturnValue(false);
    expect(demoProvider()).toBe('direct_ml');
  });
});
