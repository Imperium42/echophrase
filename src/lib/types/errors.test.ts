// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { describe, it, expect } from 'vitest';
import { asPlainError, classifyRecordingError } from './errors.ts';

describe('classifyRecordingError', () => {
  it('still treats a raw "audio" message as a microphone problem', () => {
    expect(classifyRecordingError('audio device lost').type).toBe('audio_device');
  });

  it('shows plain (file) errors verbatim even when they mention audio', () => {
    const msg = asPlainError('Transcription failed: This file has no audio track.');
    expect(classifyRecordingError(msg)).toEqual({ message: msg, type: 'generic' });
  });
});
