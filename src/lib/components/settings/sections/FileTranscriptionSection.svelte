<!--
SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC

SPDX-License-Identifier: MPL-2.0
-->

<script lang="ts">
  /**
   * Audio File Transcription Section
   *
   * Explanation only (no setting): drag an audio/video file onto the window to
   * transcribe it. The length cap comes from the backend (`get_audio_file_support`,
   * derived from MAX_FILE_SAMPLES) so the number is never hard-coded here.
   */

  import { onMount } from 'svelte';
  import { SettingsSection } from '../primitives';
  import SettingRow from '../primitives/SettingRow.svelte';
  import { t } from '#lib/locales/index.ts';
  import { getAudioFileSupport } from '#lib/utils/audioFileSupport.ts';

  let maxHours = $state<number | null>(null);

  onMount(async () => {
    try {
      const support = await getAudioFileSupport();
      maxHours = Math.floor(support.max_seconds / 3600);
    } catch (e) {
      console.error('get_audio_file_support failed', e);
    }
  });

  const explanation = $derived(
    maxHours === null
      ? t('fileTranscription.dragHintNoLimit')
      : t('fileTranscription.dragHint', { hours: String(maxHours) })
  );
</script>

<SettingsSection title={t('fileTranscription.title')} icon="file-volume">
  <SettingRow label={explanation} hint={t('fileTranscription.formatsHint')} />
</SettingsSection>
