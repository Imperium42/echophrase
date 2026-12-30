// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { get } from 'svelte/store';

const tauri = vi.hoisted(() => ({ invoke: vi.fn() }));
const output = vi.hoisted(() => ({ handleOutput: vi.fn() }));

vi.mock('@tauri-apps/api/core', () => ({ invoke: tauri.invoke }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }));
vi.mock('#lib/composables/useOutputHandler.ts', () => ({ useOutputHandler: () => output }));
vi.mock('#lib/composables/useTauriSettings.ts', async () => {
  const { writable } = await import('svelte/store');
  return { tauriSettings: writable({}) };
});

import { tauriSettings } from './useTauriSettings';
import { useRecording } from './useRecording';

const SPOKEN = 'Er kommt um acht.';
const FILTERED = 'kommt acht.';

describe('filler word filter in the output pipeline', () => {
  beforeEach(() => {
    window.__TAURI_INTERNALS__ = {};
    output.handleOutput.mockReset().mockResolvedValue({ success: true });
    tauri.invoke.mockReset().mockImplementation(async (command: string) => {
      if (command === 'get_audio_file_support') return { extensions: ['wav'], maxHours: 2 };
      const transcribes = ['transcribe_audio', 'stop_audio_recording_and_transcribe'];
      return transcribes.includes(command) ? SPOKEN : null;
    });
  });
  afterEach(() => {
    delete window.__TAURI_INTERNALS__;
  });

  function select(model: string) {
    (tauriSettings as unknown as { set: (value: unknown) => void }).set({
      model,
      remove_filler_words: true,
      output_to: ['copy_to_clipboard'],
      append_space_complete: false,
    });
  }

  type Recording = ReturnType<typeof useRecording>;
  const paths: Record<string, (recording: Recording) => Promise<void>> = {
    file: recording => recording.transcribeFilePaths(['C:/clips/talk.wav']),
    dictation: recording => recording.stopRecording(),
  };

  /** What reaches the clipboard for one transcription with `model` selected. */
  async function outputText(run: (typeof paths)[string], model: string) {
    select(model);
    const recording = useRecording();
    await vi.waitFor(() => expect(get(recording.serverStatus)).toBe('ready'));
    await run(recording);
    return output.handleOutput.mock.calls[0]?.[0];
  }

  for (const [name, run] of Object.entries(paths)) {
    it(`${name}: runs for Parakeet`, async () => {
      expect(await outputText(run, 'parakeet-tdt-0.6b-v3')).toBe(FILTERED);
    });

    it(`${name}: is skipped for a model that cleans its own transcripts`, async () => {
      expect(await outputText(run, 'cohere-transcribe-2-nano')).toBe(SPOKEN);
    });
  }
});
