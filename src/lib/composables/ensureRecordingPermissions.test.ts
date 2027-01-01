// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { describe, it, expect, vi, beforeEach } from 'vitest';

const mocks = vi.hoisted(() => ({
  mic: vi.fn(),
  ask: vi.fn(),
  openMic: vi.fn(),
  paste: vi.fn(),
  modal: vi.fn(),
  explained: vi.fn(),
}));

vi.mock('#lib/composables/useMicPermission.ts', () => ({
  refreshMicPermissionStatus: mocks.mic,
  ensureMicPermission: mocks.ask,
  openMicSystemSettings: mocks.openMic,
}));
vi.mock('#lib/composables/useAccessibilityPermission.ts', () => ({
  refreshAccessibilityPermission: mocks.paste,
  showAccessibilityModal: { set: mocks.modal },
  setExplainedAtPress: mocks.explained,
}));

import { ensureRecordingPermissions } from './ensureRecordingPermissions.ts';

describe('ensureRecordingPermissions', () => {
  beforeEach(() => {
    vi.resetAllMocks();
    mocks.mic.mockResolvedValue('authorized');
    mocks.paste.mockResolvedValue(true);
  });

  it('records when everything is granted', async () => {
    expect(await ensureRecordingPermissions(['paste_at_cursor'])).toBe('ok');
    expect(mocks.modal).not.toHaveBeenCalled();
  });

  it('explains Accessibility at press time but still records', async () => {
    mocks.paste.mockResolvedValue(false);
    expect(await ensureRecordingPermissions(['paste_at_cursor'])).toBe('ok');
    expect(mocks.modal).toHaveBeenCalledWith(true);
    expect(mocks.explained).toHaveBeenCalledWith(true);
  });

  it('ignores Accessibility when nothing is pasted', async () => {
    mocks.paste.mockResolvedValue(false);
    expect(await ensureRecordingPermissions(['copy_to_clipboard'])).toBe('ok');
    expect(mocks.paste).not.toHaveBeenCalled();
  });

  it('asks for the mic when it was never asked', async () => {
    mocks.mic.mockResolvedValue('not_determined');
    mocks.ask.mockResolvedValue('authorized');
    expect(await ensureRecordingPermissions([])).toBe('blocked');
    expect(mocks.ask).toHaveBeenCalled();
  });

  it('reports a denied mic', async () => {
    mocks.mic.mockResolvedValue('denied');
    expect(await ensureRecordingPermissions([])).toBe('mic-denied');
    expect(mocks.openMic).toHaveBeenCalled();
  });
});
