// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

/**
 * Whether this OS version still gets new releases (`commands/os_support.rs`).
 * Fails open: anything unexpected reports "supported", so ordinary users keep
 * their updates.
 */
export interface OsSupport {
  /** True when no newer release will run on this OS version. */
  endOfLife: boolean;
  osVersion: string | null;
  minimumVersion: string | null;
}

const SUPPORTED: OsSupport = { endOfLife: false, osVersion: null, minimumVersion: null };

let cached: OsSupport | null = null;

/** Cached for the session: the OS version cannot change while the app runs. */
export async function getOsSupport(): Promise<OsSupport> {
  if (cached) return cached;
  try {
    const { invoke } = await import('@tauri-apps/api/core');
    const raw = await invoke<{
      end_of_life: boolean;
      os_version: string | null;
      minimum_version: string | null;
    }>('get_os_support');
    cached = {
      endOfLife: Boolean(raw?.end_of_life),
      osVersion: raw?.os_version ?? null,
      minimumVersion: raw?.minimum_version ?? null,
    };
  } catch {
    cached = SUPPORTED;
  }
  return cached;
}
