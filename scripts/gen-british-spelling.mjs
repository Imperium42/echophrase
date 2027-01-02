#!/usr/bin/env node
// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

/**
 * Build src/lib/data/british-spelling.json (US -> UK spelling, whole words) from
 * VarCon, Kevin Atkinson's list of English spelling variants. Run from the repo root:
 *
 *   node scripts/gen-british-spelling.mjs
 *
 * The source is pinned by commit and SHA256. Its license: LICENSES/LicenseRef-VarCon.txt.
 * Format of the source: https://wordlist.aspell.net/varcon-readme
 *
 * A word is left out when its UK spelling depends on the meaning (check/cheque,
 * program/programme), so the result is safe to apply without reading the sentence.
 */

import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const COMMIT = "7e41e52afd0a6f28e5c93faa504d123da7635db3";
const SHA256 = "75af63da46ec12d7eb14b9f1ba8d3898d484dd6872755b73c921b215875a3629";
const URL = `https://raw.githubusercontent.com/en-wl/wordlist/${COMMIT}/varcon/varcon.txt`;
const OUT = resolve(
  dirname(fileURLToPath(import.meta.url)),
  "../src/lib/data/british-spelling.json",
);

/** VarCon rates how rare a word is (10 = very common). Above this its data has errors. */
const MAX_LEVEL = 60;
/** ...except in entries its authors checked against dictionaries. */
const MAX_LEVEL_VERIFIED = 70;

/**
 * Pairs VarCon lists that we do not want: a different word rather than a different
 * spelling, a slur, or a form that is just as usual in the UK. A stem also covers
 * its endings ("adapter" -> "adapters").
 */
const EXCLUDED_STEMS = [
  "cardie", "dolor", "fayer", "grecism", "novene", "patine", "porer", "tambura",
  "dike", "ecus",
  "adapter", "advisor", "ambiance", "asshole", "backpedal", "costumier", "dryly",
  "fagot", "flier", "flutist", "gibe", "hankie", "hippie", "lasagna", "math",
  "oversize", "peddler", "performative", "perv", "preprogram", "slier", "sliest",
  "specialt", "subspecialt", "sweepstakes", "tidbit", "unbeknownst", "whiskey",
];

/** VarCon inflects every adjective ("colorfuler"); nobody says these. */
const NONSENSE_FORM =
  /(?:abl|mental|savori|vapori|(?:ful|less|able|ical|ional|ioral|eal|etic|istic|ous|some|ed|edd|lor[r]?|ter[r]|her[r]|zant|ic))(?:er|est)$|l(?:ier|iest)$|nesses$/;

const isExcluded = (word) => EXCLUDED_STEMS.some((stem) => word.startsWith(stem));

/** "A Cv: color / B C D: colour | <N> note" -> [{ tags, word }] */
function parseLine(line) {
  const [body] = line.split(/ [|#]/);
  return body.split(" / ").map((entry) => {
    const colon = entry.indexOf(": ");
    return {
      tags: entry.slice(0, colon).trim().split(/\s+/),
      word: entry.slice(colon + 2).trim(),
    };
  });
}

/** Tag "A" or "A." = the preferred (or an equally good) form. */
const isPreferred = (entry, category) =>
  entry.tags.includes(category) || entry.tags.includes(`${category}.`);

export function buildSpellings(varcon) {
  const british = new Map();
  const ambiguous = new Set();
  let usable = false;

  for (const line of varcon.split(/\r?\n/)) {
    if (line.startsWith("#")) {
      const header = line.match(/^# .*\(level (\d+)\)/);
      if (line.startsWith("# ")) {
        const limit = line.includes("<verified>") ? MAX_LEVEL_VERIFIED : MAX_LEVEL;
        usable = header !== null && Number(header[1]) <= limit;
      }
      continue;
    }
    // "(-)" marks an archaic sense ("bark", the ship).
    if (!line.trim() || line.includes("(-)")) continue;

    const entries = parseLine(line);
    const ukForms = entries.filter((entry) => isPreferred(entry, "B"));
    for (const us of entries.filter((entry) => isPreferred(entry, "A"))) {
      // The US form is fine in the UK in this sense, or there is no single UK form.
      if (ukForms.length !== 1 || ukForms.includes(us)) {
        ambiguous.add(us.word);
        continue;
      }
      if (!usable) continue;
      british.set(us.word, (british.get(us.word) ?? new Set()).add(ukForms[0].word));
    }
  }

  const pairs = [...british]
    .filter(([us, uk]) => uk.size === 1 && !ambiguous.has(us))
    .map(([us, uk]) => [us, [...uk][0]])
    .filter(([us, uk]) => /^[a-z]+$/.test(us) && /^[a-z]+$/.test(uk))
    .filter(([us]) => !isExcluded(us) && !NONSENSE_FORM.test(us));
  return Object.fromEntries(pairs.sort(([a], [b]) => (a < b ? -1 : 1)));
}

const response = await fetch(URL);
if (!response.ok) throw new Error(`Download failed: HTTP ${response.status} for ${URL}`);
const bytes = Buffer.from(await response.arrayBuffer());
const hash = createHash("sha256").update(bytes).digest("hex");
if (hash !== SHA256) throw new Error(`varcon.txt hash mismatch: got ${hash}`);

const spellings = buildSpellings(bytes.toString("latin1"));
mkdirSync(dirname(OUT), { recursive: true });
writeFileSync(OUT, `${JSON.stringify(spellings, null, 2)}\n`);
console.log(`Wrote ${Object.keys(spellings).length} words to ${OUT}`);
