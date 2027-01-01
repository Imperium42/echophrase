<!--
SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC

SPDX-License-Identifier: MPL-2.0
-->

<script lang="ts">
  /**
   * Warning Tooltip
   *
   * Amber triangle icon that reveals a tooltip on hover. Visually distinct from
   * HintTooltip's neutral "?" - use this to flag a gotcha the user should know
   * about before flipping a setting on.
   */

  import { tooltip } from '#lib/actions/tooltip.ts';

  interface Props {
    /** Tooltip text shown on hover */
    warning: string;
  }

  let { warning }: Props = $props();
</script>

<span class="warning-trigger" use:tooltip={{ text: warning, variant: 'warning' }}>
  <svg
    class="warning-icon"
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    stroke-width="2"
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true"
  >
    <path
      d="M10.29 3.86L1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0z"
    />
    <line x1="12" y1="9" x2="12" y2="13" />
    <line x1="12" y1="17" x2="12.01" y2="17" />
  </svg>
</span>

<style>
  .warning-trigger {
    display: inline-flex;
    align-items: center;
    cursor: help;
  }

  .warning-icon {
    width: 0.85rem;
    height: 0.85rem;
    color: #d97706;
    transition: color 0.15s ease;
  }

  .warning-trigger:hover .warning-icon {
    color: #f59e0b;
  }
</style>
