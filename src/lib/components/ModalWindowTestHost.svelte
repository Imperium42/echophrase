<!--
SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC

SPDX-License-Identifier: MPL-2.0
-->

<script lang="ts">
  /**
   * Test-only harness: a page control with a `ModalWindow` over it, so the
   * focus trap can be tested against something focusable outside the dialog.
   * Not part of the app - only imported from ModalWindow.test.ts.
   */
  import ModalWindow from './ModalWindow.svelte';

  interface Props {
    isOpen?: boolean;
  }

  let { isOpen = true }: Props = $props();
</script>

<button data-testid="outside">outside</button>

<ModalWindow {isOpen} onClose={() => {}} hideCloseButton>
  <button data-testid="first">first</button>
  <button data-testid="last">last</button>
</ModalWindow>
