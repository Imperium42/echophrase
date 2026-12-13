<!--
SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC

SPDX-License-Identifier: MPL-2.0
-->

<script lang="ts">
  /**
   * Whole-window drop target for file transcription (main window only).
   *
   * Listens at the webview layer: HTML5 drop events in Tauri webviews carry no
   * filesystem paths. Stands down while the custom-model import modal is open,
   * since that modal has its own drop zone on the same webview. Not registered
   * on WSL, where cross-OS drops never arrive (same rule as the import modal).
   */

  import { onMount } from 'svelte';
  import { get } from 'svelte/store';
  import { Icon } from '#lib/icons/index.ts';
  import { t } from '#lib/locales/index.ts';
  import { platformCache } from '#lib/stores/platformCache.ts';
  import { showImportCustomModelModal } from '#lib/stores/pageStore.ts';

  interface Props {
    /** Called with every dropped path; validation happens in the caller. */
    onDrop: (paths: string[]) => void;
  }

  let { onDrop }: Props = $props();

  let dragActive = $state(false);

  async function focusWindow(): Promise<void> {
    try {
      const { getCurrentWindow } = await import('@tauri-apps/api/window');
      await getCurrentWindow().setFocus();
    } catch (err) {
      console.warn('[FileDrop] could not focus the window:', err);
    }
  }

  onMount(() => {
    if (platformCache.isWsl) return;
    let unlisten: (() => void) | undefined;
    let disposed = false;

    (async () => {
      const { getCurrentWebview } = await import('@tauri-apps/api/webview');
      const stop = await getCurrentWebview().onDragDropEvent(event => {
        if (get(showImportCustomModelModal)) {
          dragActive = false;
          return;
        }
        const { type } = event.payload;
        if (type === 'enter' || type === 'over') {
          dragActive = true;
        } else if (type === 'drop') {
          dragActive = false;
          // The drop came from another app (eg Explorer), which keeps focus;
          // bring Echophrase forward so the result is in front of the user.
          void focusWindow();
          onDrop(event.payload.paths);
        } else {
          dragActive = false;
        }
      });
      if (disposed) stop();
      else unlisten = stop;
    })();

    return () => {
      disposed = true;
      unlisten?.();
    };
  });
</script>

{#if dragActive}
  <div
    class="fixed inset-0 z-[60] flex items-center justify-center bg-zinc-950/90 pointer-events-none"
    role="presentation"
  >
    <div
      class="flex flex-col items-center gap-3 px-10 py-8 rounded-2xl border-2 border-dashed border-cyan-500/50 bg-zinc-950 text-cyan-300"
    >
      <Icon name="file-volume" class="w-10 h-10" strokeWidth={1.5} />
      <span class="text-lg font-light">{t('fileTranscription.dropTitle')}</span>
    </div>
  </div>
{/if}
