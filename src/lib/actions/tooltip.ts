// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

/**
 * Tooltip for any element: `<button use:tooltip={{ text }}>`.
 *
 * The bubble lives on <body> and is placed in viewport coordinates by
 * `placeTooltip`, so it can never be clipped by a scrolling or `contain`
 * ancestor and never leaves the window. Use this (or HintTooltip, for the "?"
 * icon) for every tooltip; a CSS-positioned bubble next to its trigger gets
 * cut off at the window edge. Styled by `.app-tooltip` in app.css.
 */

import { placeTooltip } from '#lib/utils/tooltipPlacement.ts';

export interface TooltipOptions {
  text: string;
  /** Side to open on when both fit (default below). */
  prefer?: 'above' | 'below';
  /** `warning` = amber, for a gotcha (WarningTooltip). */
  variant?: 'warning';
}

export function tooltip(node: HTMLElement, options: TooltipOptions) {
  let current = options;
  let bubble: HTMLElement | null = null;

  function place() {
    if (!bubble) return;
    const placed = placeTooltip(
      node.getBoundingClientRect(),
      { width: bubble.offsetWidth, height: bubble.offsetHeight },
      { width: window.innerWidth, height: window.innerHeight },
      current.prefer
    );
    bubble.style.left = `${placed.left}px`;
    bubble.style.top = `${placed.top}px`;
    bubble.style.setProperty('--arrow-offset', `${placed.arrowOffset}px`);
    bubble.classList.toggle('above', placed.above);
    bubble.classList.add('visible');
  }

  function show() {
    if (!current.text) return;
    if (!bubble) {
      bubble = document.createElement('span');
      bubble.className = 'app-tooltip';
      bubble.setAttribute('role', 'tooltip');
      document.body.appendChild(bubble);
    }
    bubble.textContent = current.text;
    bubble.classList.toggle('warning', current.variant === 'warning');
    // The bubble must be laid out (and so measurable) before it is placed.
    requestAnimationFrame(place);
  }

  function hide() {
    bubble?.remove();
    bubble = null;
  }

  node.addEventListener('mouseenter', show);
  node.addEventListener('mouseleave', hide);
  node.addEventListener('focus', show);
  node.addEventListener('blur', hide);
  // A click usually opens something over the trigger; do not leave the bubble on top of it.
  node.addEventListener('click', hide);

  return {
    update(next: TooltipOptions) {
      current = next;
      if (bubble) show();
    },
    destroy() {
      hide();
      node.removeEventListener('mouseenter', show);
      node.removeEventListener('mouseleave', hide);
      node.removeEventListener('focus', show);
      node.removeEventListener('blur', hide);
      node.removeEventListener('click', hide);
    },
  };
}
