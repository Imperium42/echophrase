// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

/**
 * Where a tooltip bubble goes so that all of it stays inside the window.
 *
 * The one placement rule for every tooltip in the app (HintTooltip and the
 * `tooltip` action). Pure, so the edge cases are unit-tested.
 */

/** Smallest gap kept between a bubble and the window edge. */
export const TOOLTIP_EDGE_MARGIN = 8;
/** Gap between the trigger and its bubble. */
export const TOOLTIP_GAP = 6;

export interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

export interface Size {
  width: number;
  height: number;
}

export interface TooltipPlacement {
  /** Viewport position of the bubble's top-left corner. */
  left: number;
  top: number;
  /** True when the bubble sits above the trigger. */
  above: boolean;
  /** Distance from the bubble's left edge to the trigger's center, for the arrow. */
  arrowOffset: number;
}

/**
 * Center the bubble on the trigger, then pull it back inside the window.
 * It opens on the `prefer` side and flips when that side has no room.
 */
export function placeTooltip(
  trigger: Box,
  bubble: Size,
  viewport: Size,
  prefer: 'above' | 'below' = 'below'
): TooltipPlacement {
  const center = trigger.left + trigger.width / 2;
  const maxLeft = viewport.width - bubble.width - TOOLTIP_EDGE_MARGIN;
  // The left margin wins when the bubble is wider than the window.
  const left = Math.max(Math.min(center - bubble.width / 2, maxLeft), TOOLTIP_EDGE_MARGIN);

  const aboveTop = trigger.top - TOOLTIP_GAP - bubble.height;
  const belowTop = trigger.top + trigger.height + TOOLTIP_GAP;
  const fitsAbove = aboveTop >= TOOLTIP_EDGE_MARGIN;
  const fitsBelow = belowTop + bubble.height + TOOLTIP_EDGE_MARGIN <= viewport.height;
  const above = prefer === 'above' ? fitsAbove || !fitsBelow : !fitsBelow && fitsAbove;

  return { left, top: above ? aboveTop : belowTop, above, arrowOffset: center - left };
}
