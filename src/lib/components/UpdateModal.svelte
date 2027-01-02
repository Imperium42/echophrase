<!--
SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC

SPDX-License-Identifier: MPL-2.0
-->

<script lang="ts">
  import ModalWindow from './ModalWindow.svelte';
  import { ArrowUpCircle } from '@lucide/svelte';
  import { t } from '#lib/locales/index.ts';
  import { Icon } from '#lib/icons/index.ts';
  import { WEBSITE_URLS } from '#lib/config/environment.ts';
  import { launchUrl } from '#lib/utils/launchUrl.ts';
  import { hasDevNotes, renderReleaseNotes, stripDevNotes } from '#lib/utils/releaseNotes.ts';

  interface Props {
    isOpen?: boolean;
    version?: string;
    releaseNotes?: string;
    onUpdate: () => void;
    onLater: () => void;
    /** Overrides for a non-app update (the Model Update prompt). Default: the app update texts. */
    title?: string;
    subtitle?: string;
    confirmLabel?: string;
    /** One muted line under the notes. */
    footnote?: string;
    /** A text link under the footnote (eg "Show current model in Finder"). */
    linkLabel?: string;
    onLink?: () => void;
    /** While set, replaces the confirm button with this status text (work in progress). */
    busyLabel?: string;
    /** Shown in place of the footnote when the update failed. */
    errorText?: string;
    /**
     * Package-manager install (brew/winget/Scoop): the app cannot update itself, so the
     * modal shows this upgrade command (copyable) and a hint to use the official download
     * instead of the Update Now button. The notes sit behind a text link.
     */
    managedUpgrade?: { command: string | null } | null;
    /** Picture above the notes. When it fails to load, `videoSrc` is tried. */
    imageSrc?: string;
    /** WebM clip above the notes. Hidden when the webview can't play it or it fails to load. */
    videoSrc?: string;
    /** Only one button, labelled `confirmLabel`, that closes (no update to start). */
    acknowledgeOnly?: boolean;
  }

  let {
    isOpen = false,
    version = '',
    releaseNotes = '',
    onUpdate,
    onLater,
    title,
    subtitle,
    confirmLabel,
    footnote = '',
    linkLabel = '',
    onLink,
    busyLabel = '',
    errorText = '',
    managedUpgrade = null,
    imageSrc = '',
    videoSrc = '',
    acknowledgeOnly = false,
  }: Props = $props();

  // Linux WebKitGTK plays WebM only with the right GStreamer plugins installed.
  function canPlayWebm(): boolean {
    try {
      return document.createElement('video').canPlayType('video/webm; codecs="vp9"') !== '';
    } catch {
      return false;
    }
  }
  // The sources that failed, not flags: the source changes once the version is known.
  let failedImage = $state('');
  let failedVideo = $state('');
  let showImage = $derived(!!imageSrc && failedImage !== imageSrc);
  let showVideo = $derived(!showImage && !!videoSrc && failedVideo !== videoSrc && canPlayWebm());

  // "### Developers" changelog sections stay hidden unless the user opts in.
  // Per-device convenience, so localStorage (wrapped: it can throw or be empty).
  const SHOW_DEV_KEY = 'release-notes-show-dev';
  function readShowDev(): boolean {
    try {
      return localStorage.getItem(SHOW_DEV_KEY) === '1';
    } catch {
      return false;
    }
  }
  let showDev = $state(readShowDev());
  function setShowDev(value: boolean) {
    showDev = value;
    try {
      localStorage.setItem(SHOW_DEV_KEY, value ? '1' : '0');
    } catch {
      // Not persisted; the choice still applies until the modal reloads.
    }
  }

  let showNotes = $state(false);
  let commandCopied = $state(false);
  let copiedTimeout: ReturnType<typeof setTimeout> | null = null;
  async function copyCommand() {
    if (!managedUpgrade?.command) return;
    try {
      await navigator.clipboard.writeText(managedUpgrade.command);
    } catch {
      return;
    }
    commandCopied = true;
    if (copiedTimeout) clearTimeout(copiedTimeout);
    copiedTimeout = setTimeout(() => (commandCopied = false), 1500);
  }
  let notesVisible = $derived(!managedUpgrade || showNotes);
  let hasDev = $derived(hasDevNotes(releaseNotes));
  let visibleNotes = $derived(showDev ? releaseNotes : stripDevNotes(releaseNotes));
</script>

<ModalWindow {isOpen} onClose={onLater} maxWidth="max-w-lg">
  <div class="update-modal">
    <div class="update-header">
      <ArrowUpCircle class="update-icon" strokeWidth={2} />
      <div>
        <h2 class="update-title">{title ?? t('update.updateAvailable')}</h2>
        <p class="update-version">{subtitle ?? t('update.versionLabel', { version })}</p>
      </div>
    </div>

    {#if managedUpgrade}
      {#if managedUpgrade.command}
        <p class="managed-lead">{t('update.managedLead')}</p>
        <div class="cmd-row">
          <code class="cmd">{managedUpgrade.command}</code>
          <button
            type="button"
            class="cmd-copy"
            onclick={copyCommand}
            title={commandCopied ? t('about.copied') : t('about.copyCommand')}
            aria-label={t('about.copyCommand')}
          >
            <Icon name={commandCopied ? 'check' : 'copy'} size={16} />
          </button>
        </div>
      {/if}
      <div class="managed-hint" role="note">
        <span>{t('update.managedHint')}</span>
        <button type="button" class="text-link" onclick={() => launchUrl(WEBSITE_URLS.download)}>
          {t('update.managedHintLink')}
        </button>
      </div>
      {#if releaseNotes}
        <button
          type="button"
          class="text-link notes-toggle"
          onclick={() => (showNotes = !showNotes)}
        >
          {showNotes ? t('update.hideReleaseNotes') : t('update.viewReleaseNotes')}
        </button>
      {/if}
    {/if}

    {#if showImage}
      <!-- The notes below say the same in words. -->
      <img class="whats-new-media" src={imageSrc} alt="" onerror={() => (failedImage = imageSrc)} />
    {:else if showVideo}
      <video
        class="whats-new-media"
        src={videoSrc}
        autoplay
        loop
        muted
        playsinline
        onerror={() => (failedVideo = videoSrc)}
      ></video>
    {/if}
    {#if releaseNotes && notesVisible}
      <div class="release-notes">
        <!-- eslint-disable-next-line svelte/no-at-html-tags -->
        {@html renderReleaseNotes(visibleNotes)}
      </div>
      {#if hasDev}
        <label class="filter-checkbox">
          <input
            type="checkbox"
            checked={showDev}
            onchange={e => setShowDev(e.currentTarget.checked)}
          />
          <span>{t('update.showDevChanges')}</span>
        </label>
      {/if}
    {/if}

    {#if errorText}
      <p class="update-footnote update-error">{errorText}</p>
    {:else if footnote}
      <p class="update-footnote">{footnote}</p>
    {/if}
    {#if linkLabel && onLink && !errorText}
      <button type="button" class="text-link footnote-link" onclick={onLink}>{linkLabel}</button>
    {/if}

    <div class="update-actions">
      {#if acknowledgeOnly}
        <button class="update-btn" onclick={onLater}>{confirmLabel ?? t('update.close')}</button>
      {:else}
        <!-- Once the update has started there is nothing to postpone: only the status shows. -->
        {#if !busyLabel}
          <button class="later-btn" onclick={onLater}>
            {managedUpgrade ? t('update.close') : t('update.later')}
          </button>
        {/if}
        {#if managedUpgrade}
          <!-- Nothing to install here: the package manager does it. -->
        {:else if busyLabel}
          <span class="update-busy" role="status">{busyLabel}</span>
        {:else}
          <button class="update-btn" onclick={onUpdate}>
            <ArrowUpCircle class="w-4 h-4" strokeWidth={2.5} />
            {confirmLabel ?? t('update.updateNow')}
          </button>
        {/if}
      {/if}
    </div>
  </div>
</ModalWindow>

<style>
  .update-modal {
    padding: 0.25rem 0 0.5rem;
    display: flex;
    flex-direction: column;
    gap: 1rem;
  }

  .update-header {
    display: flex;
    align-items: center;
    gap: 0.875rem;
  }

  :global(.update-icon) {
    width: 2rem;
    height: 2rem;
    color: #38bdf8;
    flex-shrink: 0;
  }

  .update-title {
    font-size: 1.125rem;
    font-weight: 600;
    color: #e4e4e7;
    margin: 0;
  }

  .update-version {
    font-size: 0.8125rem;
    color: #38bdf8;
    margin: 0.125rem 0 0;
  }

  /* Same tiny checkbox as the model download filters (ModelCategoryTabs). */
  .filter-checkbox {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    font-size: 0.75rem;
    color: #71717a;
    cursor: pointer;
    padding: 0.25rem 0;
    margin-top: -0.5rem;
    user-select: none;
  }

  .filter-checkbox input[type='checkbox'] {
    width: 0.875rem;
    height: 0.875rem;
    border-radius: 0.25rem;
    border: 1px solid #3f3f46;
    background: rgba(255, 255, 255, 0.02);
    cursor: pointer;
    accent-color: #84cc16;
  }

  .filter-checkbox:hover {
    color: #a1a1aa;
  }

  .whats-new-media {
    width: 100%;
    /* Portrait clips (a recording of the app window) would push the notes off screen. */
    max-height: 18rem;
    object-fit: contain;
    border-radius: 0.5rem;
    border: 1px solid rgba(63, 63, 70, 0.5);
    background: #09090b;
  }
  .release-notes {
    background: rgba(24, 24, 27, 0.6);
    border: 1px solid rgba(63, 63, 70, 0.5);
    border-radius: 0.5rem;
    padding: 0.875rem 1rem;
    max-height: 16rem;
    overflow-y: auto;
    font-size: 0.8125rem;
    color: #a1a1aa;
    line-height: 1.6;
  }

  .release-notes :global(h1),
  .release-notes :global(h2),
  .release-notes :global(h3) {
    color: #d4d4d8;
    font-weight: 600;
    margin: 0.75rem 0 0.25rem;
  }

  .release-notes :global(h1) {
    font-size: 1rem;
  }
  .release-notes :global(h2) {
    font-size: 0.9375rem;
  }
  .release-notes :global(h3) {
    font-size: 0.875rem;
  }

  /* A new version stands twice as far from the text above it as a section inside one. */
  .release-notes :global(h1),
  .release-notes :global(h2) {
    margin-top: 1.5rem;
  }

  .release-notes :global(h1:first-child),
  .release-notes :global(h2:first-child),
  .release-notes :global(h3:first-child) {
    margin-top: 0;
  }

  .release-notes :global(ul) {
    margin: 0.25rem 0;
    /* Tailwind's preflight resets ul to list-style: none, so the marker has to
	     be restored explicitly - padding-left alone just indents unmarked text. */
    list-style: disc outside;
    padding-left: 1.25rem;
  }

  .release-notes :global(li) {
    margin: 0.125rem 0;
  }

  .release-notes :global(strong) {
    color: #d4d4d8;
    font-weight: 600;
  }

  .release-notes :global(code) {
    background: rgba(63, 63, 70, 0.6);
    border-radius: 0.25rem;
    padding: 0.1em 0.35em;
    font-family: monospace;
    font-size: 0.875em;
    color: #7dd3fc;
  }

  .managed-lead {
    font-size: 0.8125rem;
    color: #a1a1aa;
    margin: 0 0 -0.5rem;
  }

  .cmd-row {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    background: rgba(24, 24, 27, 0.6);
    border: 1px solid rgba(63, 63, 70, 0.5);
    border-radius: 0.5rem;
    padding: 0.5rem 0.5rem 0.5rem 0.875rem;
  }

  .cmd {
    flex: 1;
    min-width: 0;
    font-family: ui-monospace, monospace;
    font-size: 0.8125rem;
    color: #7dd3fc;
    user-select: all;
    overflow-x: auto;
    white-space: nowrap;
  }

  .cmd-copy {
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    background: rgba(63, 63, 70, 0.5);
    border: 1px solid rgba(82, 82, 91, 0.5);
    border-radius: 0.375rem;
    padding: 0.375rem;
    color: #a1a1aa;
    cursor: pointer;
  }

  .cmd-copy:hover {
    background: rgba(82, 82, 91, 0.6);
    color: #e4e4e7;
  }

  .managed-hint {
    background: rgba(56, 189, 248, 0.08);
    border: 1px solid rgba(56, 189, 248, 0.25);
    border-radius: 0.5rem;
    padding: 0.625rem 0.875rem;
    font-size: 0.75rem;
    line-height: 1.5;
    color: #a1a1aa;
    text-wrap: pretty;
  }

  .text-link {
    background: none;
    border: none;
    padding: 0;
    font-size: inherit;
    color: #38bdf8;
    cursor: pointer;
    text-decoration: underline;
    text-underline-offset: 2px;
  }

  .footnote-link {
    align-self: flex-start;
    font-size: 0.75rem;
  }

  .text-link:hover {
    color: #7dd3fc;
  }

  .notes-toggle {
    align-self: flex-start;
    font-size: 0.75rem;
    margin-top: -0.5rem;
  }

  .update-footnote {
    font-size: 0.75rem;
    color: #71717a;
    margin: -0.25rem 0 0;
  }

  .update-error {
    color: #f87171;
  }

  .update-busy {
    display: flex;
    align-items: center;
    padding: 0.5rem 0.25rem;
    font-size: 0.8125rem;
    color: #38bdf8;
  }

  .update-actions {
    display: flex;
    justify-content: flex-end;
    gap: 0.75rem;
    margin-top: 0.25rem;
  }

  .later-btn {
    background: rgba(63, 63, 70, 0.5);
    border: 1px solid rgba(82, 82, 91, 0.5);
    border-radius: 0.375rem;
    padding: 0.5rem 1rem;
    font-size: 0.8125rem;
    color: #a1a1aa;
    cursor: pointer;
    transition: all 0.15s ease;
  }

  .later-btn:hover {
    background: rgba(82, 82, 91, 0.6);
  }

  .update-btn {
    display: flex;
    align-items: center;
    gap: 0.375rem;
    background: linear-gradient(135deg, #0ea5e9, #2563eb);
    border: none;
    border-radius: 0.375rem;
    padding: 0.5rem 1rem;
    font-size: 0.8125rem;
    font-weight: 500;
    color: white;
    cursor: pointer;
    transition: opacity 0.15s ease;
  }

  .update-btn:hover {
    opacity: 0.9;
  }
</style>
