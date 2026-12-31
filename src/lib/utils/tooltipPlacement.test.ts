// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

import { describe, it, expect } from 'vitest';
import { placeTooltip, TOOLTIP_EDGE_MARGIN } from './tooltipPlacement';

const viewport = { width: 666, height: 760 };
const bubble = { width: 260, height: 30 };

describe('placeTooltip', () => {
  it('centers the bubble on the trigger when there is room', () => {
    const placed = placeTooltip({ left: 300, top: 400, width: 60, height: 20 }, bubble, viewport);
    expect(placed.left).toBe(200);
    expect(placed.arrowOffset).toBe(130);
    expect(placed.above).toBe(false);
    expect(placed.top).toBe(426);
  });

  it('never lets the bubble leave the window on the left', () => {
    // The history rule tag: a small trigger close to the left edge.
    const placed = placeTooltip({ left: 20, top: 400, width: 60, height: 20 }, bubble, viewport);
    expect(placed.left).toBe(TOOLTIP_EDGE_MARGIN);
    expect(placed.arrowOffset).toBe(42);
  });

  it('never lets the bubble leave the window on the right', () => {
    const placed = placeTooltip({ left: 620, top: 400, width: 40, height: 20 }, bubble, viewport);
    expect(placed.left + bubble.width).toBe(viewport.width - TOOLTIP_EDGE_MARGIN);
  });

  it('flips above when there is no room below, and below when none above', () => {
    const low = placeTooltip({ left: 300, top: 740, width: 60, height: 16 }, bubble, viewport);
    expect(low.above).toBe(true);
    expect(low.top).toBe(704);
    const high = placeTooltip(
      { left: 300, top: 10, width: 60, height: 16 },
      bubble,
      viewport,
      'above'
    );
    expect(high.above).toBe(false);
  });

  it('opens above when asked and there is room', () => {
    const placed = placeTooltip(
      { left: 300, top: 400, width: 60, height: 20 },
      bubble,
      viewport,
      'above'
    );
    expect(placed.above).toBe(true);
    expect(placed.top).toBe(364);
  });

  it('keeps the left edge visible when the bubble is wider than the window', () => {
    const placed = placeTooltip(
      { left: 100, top: 400, width: 60, height: 20 },
      { width: 900, height: 30 },
      viewport
    );
    expect(placed.left).toBe(TOOLTIP_EDGE_MARGIN);
  });
});
