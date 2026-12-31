<!--
SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC

SPDX-License-Identifier: MPL-2.0
-->

<script lang="ts">
  /**
   * Hint Tooltip
   *
   * Small question-mark icon that reveals a tooltip on hover.
   * Shared primitive - use this instead of inlining the SVG + CSS everywhere.
   *
   * The bubble is positioned in JS (viewport-fixed, clamped to stay on
   * screen) rather than CSS `position: absolute` relative to the trigger -
   * an absolute bubble gets silently clipped whenever the trigger sits
   * inside a scrolling container (eg a candidate list with
   * `overflow-y: auto`), which cuts the text off mid-sentence instead of
   * showing it.
   *
   * The bubble is additionally PORTALED to <body>. `position: fixed` alone
   * is not enough: any ancestor with `contain` (ModalWindow's backdrop uses
   * `contain: layout style paint`), `transform`, or `filter` becomes the
   * containing block, re-introducing clipping inside scrollers - this is
   * exactly what truncated the HF variant hints mid-sentence.
   *
   * Usage:
   *   <HintTooltip hint="This is the explanation" />
   */

  import { placeTooltip } from '#lib/utils/tooltipPlacement.ts';

  let { hint }: { hint: string } = $props();

  /** Svelte action: move the element to <body> so no ancestor can clip it. */
  function portal(node: HTMLElement) {
    document.body.appendChild(node);
    return {
      destroy() {
        node.remove();
      },
    };
  }

  let triggerEl: HTMLElement | undefined = $state();
  let tooltipEl: HTMLElement | undefined = $state();
  let visible = $state(false);
  let top = $state(0);
  let left = $state(0);
  let arrowOffset = $state(0);
  let above = $state(false);

  function position() {
    if (!triggerEl || !tooltipEl) return;
    const placed = placeTooltip(
      triggerEl.getBoundingClientRect(),
      { width: tooltipEl.offsetWidth, height: tooltipEl.offsetHeight },
      { width: window.innerWidth, height: window.innerHeight }
    );
    ({ left, top, above, arrowOffset } = placed);
  }

  function show() {
    visible = true;
    // Bubble must render (and have a measurable width) before positioning.
    requestAnimationFrame(position);
  }

  function hide() {
    visible = false;
  }
</script>

<span
  class="hint-trigger"
  bind:this={triggerEl}
  onmouseenter={show}
  onmouseleave={hide}
  onfocus={show}
  onblur={hide}
  onclick={e => e.stopPropagation()}
  onkeydown={e => {
    if (e.key === 'Enter' || e.key === ' ') e.stopPropagation();
  }}
  role="button"
  aria-label={hint}
  tabindex="0"
>
  <svg class="hint-icon" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">
    <path d="M8 15A7 7 0 1 1 8 1a7 7 0 0 1 0 14zm0 1A8 8 0 1 0 8 0a8 8 0 0 0 0 16z" />
    <path
      d="M5.255 5.786a.237.237 0 0 0 .241.247h.825c.138 0 .248-.113.266-.25.09-.656.54-1.134 1.342-1.134.686 0 1.314.343 1.314 1.168 0 .635-.374.927-.965 1.371-.673.489-1.206 1.06-1.168 1.987l.003.217a.25.25 0 0 0 .25.246h.811a.25.25 0 0 0 .25-.25v-.105c0-.718.273-.927 1.01-1.486.609-.463 1.244-.977 1.244-2.056 0-1.511-1.276-2.241-2.673-2.241-1.267 0-2.655.59-2.75 2.286zm1.557 5.763c0 .533.425.927 1.01.927.609 0 1.028-.394 1.028-.927 0-.552-.42-.94-1.029-.94-.584 0-1.009.388-1.009.94z"
    />
  </svg>
  <span
    class="app-tooltip"
    class:visible
    class:above
    bind:this={tooltipEl}
    use:portal
    style="top: {top}px; left: {left}px; --arrow-offset: {arrowOffset}px;"
  >
    {hint}
  </span>
</span>

<style>
  .hint-trigger {
    position: relative;
    display: inline-flex;
    align-items: center;
    cursor: help;
  }

  .hint-icon {
    width: 0.75rem;
    height: 0.75rem;
    color: var(--color-hint);
    transition: color 0.15s ease;
  }

  .hint-trigger:hover .hint-icon {
    color: var(--color-hint-hover);
  }

  /* The bubble itself is `.app-tooltip` in app.css, shared with the tooltip action. */
</style>
