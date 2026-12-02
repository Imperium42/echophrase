// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { describe, it, expect } from 'vitest';
import { fireEvent, render, waitFor } from '@testing-library/svelte';
import ModalWindowTestHost from './ModalWindowTestHost.svelte';

/**
 * The focus trap of the shared modal. Seen in the app: with the Model Update
 * prompt open, Tab reached the Settings gear behind it and Enter opened
 * Settings. A modal must take focus when it opens and keep Tab inside.
 */
describe('ModalWindow focus trap', () => {
  function open() {
    const { getByTestId } = render(ModalWindowTestHost);
    return {
      outside: getByTestId('outside'),
      first: getByTestId('first'),
      last: getByTestId('last'),
    };
  }

  /** True when the trap handled the key itself (the browser default was cancelled). */
  async function pressTab(shiftKey = false): Promise<boolean> {
    return !(await fireEvent.keyDown(window, { key: 'Tab', shiftKey }));
  }

  it('moves focus into a modal that is already open when it mounts', async () => {
    const { first } = open();
    await waitFor(() => expect(first).toHaveFocus());
  });

  it('pulls Tab into the modal when focus is outside it', async () => {
    const { outside, first } = open();
    await waitFor(() => expect(first).toHaveFocus());
    outside.focus();

    expect(await pressTab()).toBe(true);
    expect(first).toHaveFocus();
  });

  it('pulls Shift+Tab into the modal when focus is outside it', async () => {
    const { outside, first, last } = open();
    await waitFor(() => expect(first).toHaveFocus());
    outside.focus();

    expect(await pressTab(true)).toBe(true);
    expect(last).toHaveFocus();
  });

  it('wraps at both ends and leaves Tab alone in between', async () => {
    const { first, last } = open();
    await waitFor(() => expect(first).toHaveFocus());

    // first -> last is the browser's own move: the trap must not cancel it
    expect(await pressTab()).toBe(false);

    last.focus();
    expect(await pressTab()).toBe(true);
    expect(first).toHaveFocus();

    expect(await pressTab(true)).toBe(true);
    expect(last).toHaveFocus();
  });
});
