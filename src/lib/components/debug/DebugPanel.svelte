<!--
SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC

SPDX-License-Identifier: MPL-2.0
-->

<script lang="ts">
  import { mustInvoke } from '#lib/ipc/invoke.ts';
  import { debugHidden } from '#lib/stores/debugVisibility.ts';
  import { demoChromeHidden } from '#lib/stores/demo.ts';
  import { bannersHidden } from '#lib/stores/bannerVisibility.ts';
  import { onboardingStore } from '#lib/stores/onboarding.ts';
  import { modelStore } from '#lib/stores/modelStore.ts';
  import { isUnsupportedMac } from '#lib/stores/platformCache.ts';
  import { debugShowMockUpdate, isUpdateAvailable } from '#lib/stores/updater.ts';
  import { debugShowWhatsNew } from '#lib/stores/whatsNew.ts';
  import { getVersion } from '@tauri-apps/api/app';
  import { requestDemo } from '#lib/services/demoService.ts';
  import { Icon } from '#lib/icons/index.ts';

  // Whether the row of debug buttons is fanned out
  let showDebugButtons = false;
</script>

{#if import.meta.env.DEV && !$debugHidden && !$demoChromeHidden}
  <div
    class="fixed left-4 z-[10000] {$isUnsupportedMac
      ? 'top-[10.5rem]'
      : $isUpdateAvailable
        ? 'top-14'
        : 'top-3'}"
  >
    <div class="flex flex-wrap gap-2 relative z-10 max-w-[calc(100vw/var(--ui-zoom,1)_-_8rem)]">
      <button
        on:click={() => {
          showDebugButtons = !showDebugButtons;
        }}
        class="bg-zinc-800/80 backdrop-blur-sm px-2 py-1 rounded text-xs text-zinc-400 hover:text-zinc-300 border border-zinc-700/50 cursor-pointer opacity-50 hover:opacity-100 focus:opacity-100 transition-opacity"
      >
        Debug
      </button>

      {#if showDebugButtons}
        <button
          on:click={() => window.location.reload()}
          class="bg-zinc-800/80 backdrop-blur-sm px-2 py-1 rounded text-xs text-zinc-400 hover:text-zinc-300 border border-zinc-700/50 cursor-pointer whitespace-nowrap"
          title="Reload webview (F5 / Fn+F5 on Mac)"
          aria-label="Reload webview"
        >
          <Icon name="refresh" size={14} />
        </button>

        <button
          on:click={async () => {
            try {
              await mustInvoke('toggle_devtools');
            } catch (e) {
              console.error('[Debug] Failed to toggle devtools:', e);
            }
          }}
          class="bg-zinc-800/80 backdrop-blur-sm px-2 py-1 rounded text-xs text-zinc-400 hover:text-zinc-300 border border-zinc-700/50 cursor-pointer whitespace-nowrap"
          title="Ctrl+Shift+I"
        >
          DevTools
        </button>

        <!-- The splash normally only exists between process start and the
             frontend calling show_main_window, which is far too brief to
             inspect. This shows the real splash window for 10s on demand. -->
        <button
          on:click={async () => {
            try {
              await mustInvoke('debug_show_splash');
            } catch (e) {
              console.error('[Debug] Failed to show splash:', e);
            }
          }}
          class="bg-zinc-800/80 backdrop-blur-sm px-2 py-1 rounded text-xs text-zinc-400 hover:text-zinc-300 border border-zinc-700/50 cursor-pointer whitespace-nowrap"
          title="Show the splash window for 10 seconds"
        >
          Splash
        </button>

        <!-- Unload + reload the transcription model to profile cold-load time.
             Fires the normal model-preload-started/finished events so the
             spinner and timing log work exactly like first-boot. -->
        <button
          on:click={async () => {
            try {
              // reloadModel() (unload_model -> preload), NOT clearCache():
              // clearCache only drops the Candle cache, so it never evicted a
              // resident Qwen3/ONNX model and never cleared Rust's LOADED_MODEL
              // record - leaving this button a no-op that reported "0ms cached"
              // instead of the cold-load profile it advertises.
              await modelStore.reloadModel();
            } catch (e) {
              console.error('[Debug] Reload model failed:', e);
            }
          }}
          class="bg-indigo-800/80 backdrop-blur-sm px-2 py-1 rounded text-xs text-indigo-300 hover:text-indigo-200 border border-indigo-700/50 cursor-pointer whitespace-nowrap"
          title="Unload then preload the model - watch console for timing (cold-start profile)"
        >
          <span class="inline-flex items-center gap-1"
            ><Icon name="refresh" size={12} />Reload model</span
          >
        </button>

        <!-- Resets all FTUE state (onboarding + history peek). Calls onboardingStore.reset()
             which clears FTUE_KEYS and dispatches 'ftue-reset' event.
             If you add new FTUE localStorage keys, update FTUE_KEYS in onboarding.ts. -->
        <button
          on:click={() => onboardingStore.reset()}
          class="bg-purple-800/80 backdrop-blur-sm px-2 py-1 rounded text-xs text-purple-400 hover:text-purple-300 border border-purple-700/50 cursor-pointer whitespace-nowrap"
          title="Reset and show welcome screen"
        >
          <span class="inline-flex items-center gap-1"
            ><Icon name="celebrate" size={12} />Welcome</span
          >
        </button>

        <!-- Scripted marketing demo: reloads the window, then 10s later a fake cursor clicks Record, 2s later Stop,
             then a canned transcription appears. Click again while running to cancel.
             Never touches the real recorder/backend. See services/demoService.ts. -->
        <button
          on:click={requestDemo}
          class="bg-fuchsia-800/80 backdrop-blur-sm px-2 py-1 rounded text-xs text-fuchsia-400 hover:text-fuchsia-300 border border-fuchsia-700/50 cursor-pointer whitespace-nowrap"
          title="Scripted record demo: opens options, reloads, then runs (click again while running to cancel)"
        >
          <span class="inline-flex items-center gap-1"
            ><Icon name="mouse-click" size={12} />Demo</span
          >
        </button>

        <!-- Resets ONLY this session's history hint flag, so the gold "Hover for
             history" chevron plays again 5s after the next run's toast is gone.
             Grouped with Welcome: both are FTUE resets. -->
        <button
          on:click={() => {
            window.dispatchEvent(new CustomEvent('history-peek-reset'));
          }}
          class="bg-purple-800/80 backdrop-blur-sm px-2 py-1 rounded text-xs text-purple-400 hover:text-purple-300 border border-purple-700/50 cursor-pointer whitespace-nowrap"
          title="Reset this session's history hint so it replays after the next run"
        >
          <span class="inline-flex items-center gap-1"
            ><Icon name="book" size={12} />History FTUE</span
          >
        </button>

        <!-- Plays the history hint right now (no run needed, doesn't mark it seen). -->
        <button
          on:click={() => {
            // Collapse the fan-out so it doesn't cover the hint while it plays.
            showDebugButtons = false;
            window.dispatchEvent(new CustomEvent('history-hint-preview'));
          }}
          class="bg-purple-800/80 backdrop-blur-sm px-2 py-1 rounded text-xs text-purple-400 hover:text-purple-300 border border-purple-700/50 cursor-pointer whitespace-nowrap"
          title="Show the history hint now (preview only, doesn't count as seen)"
        >
          <span class="inline-flex items-center gap-1"
            ><Icon name="chevron-left" size={12} />History Hint</span
          >
        </button>

        <button
          on:click={() => debugShowMockUpdate()}
          class="bg-sky-800/80 backdrop-blur-sm px-2 py-1 rounded text-xs text-sky-300 hover:text-sky-200 border border-sky-700/50 cursor-pointer whitespace-nowrap"
          title="Show update-available modal with mock release notes"
        >
          <span class="inline-flex items-center gap-1"
            ><Icon name="update-available" size={12} />Updater</span
          >
        </button>

        <button
          on:click={async () => debugShowWhatsNew(await getVersion().catch(() => ''))}
          class="bg-sky-800/80 backdrop-blur-sm px-2 py-1 rounded text-xs text-sky-300 hover:text-sky-200 border border-sky-700/50 cursor-pointer whitespace-nowrap"
          title="Show the post-update What's new popup (doesn't count as seen)"
        >
          <span class="inline-flex items-center gap-1"
            ><Icon name="sparkles" size={12} />What's New</span
          >
        </button>

        <!-- Capture group: temporarily clear the screen for a stream or promo
             video. Both windows self-expire after 5m; F4 cancels either one. -->
        <button
          on:click={() => debugHidden.hideFor5Minutes()}
          class="bg-zinc-800/80 backdrop-blur-sm px-2 py-1 rounded text-xs text-zinc-400 hover:text-zinc-300 border border-zinc-700/50 cursor-pointer whitespace-nowrap"
          title="Hide debug button/settings for 5m; F4 to cancel"
        >
          <span class="inline-flex items-center gap-1"
            ><Icon name="eye-off" size={12} />Hide 5m</span
          >
        </button>

        <button
          on:click={() => bannersHidden.hideFor5Minutes()}
          class="bg-zinc-800/80 backdrop-blur-sm px-2 py-1 rounded text-xs text-zinc-400 hover:text-zinc-300 border border-zinc-700/50 cursor-pointer whitespace-nowrap"
          title="Hide the top-left update banner for 5m; F4 to cancel"
        >
          <span class="inline-flex items-center gap-1"
            ><Icon name="eye-off" size={12} />Hide Banners 5m</span
          >
        </button>
      {/if}
    </div>
  </div>
{/if}
