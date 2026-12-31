# Plan: spoken languages and model filters

Status: phases 1-3 implemented 2026-12-31 on `feat/cohere-transcribe` (not released yet).
Phase 4 is still an open spike. Delete this file when the work ships.

What differs from the text below: the picker's recommendation comes from the backend
(`get_model_recommendation` takes the filter's languages), so there is no `recommendModel`
in TypeScript; the rule's order is Parakeet, Parakeet Lite (English only), Nano, Qwen3-ASR,
which keeps English on a 4-6 GB GPU on Parakeet Lite as before; chips show the name in the
UI language with the native name in a tooltip. A new install pre-fills the chips from the
system locale and the keyboard languages, English included (maintainer's call, 2026-12-31).
Separate PR from the Cohere Transcribe one; that ships first.

## 1. The idea

One new setting, **Spoken Languages**, becomes the single source of truth for everything
language-related: what the model is told, which models the picker shows first, which model
is recommended, and a warning when the current model does not cover a language.

Two requests fold into it:

- "Filter models by language (multi-check)": the picker's language filter is pre-filled
  from this setting.
- "Bilingual support, or force one language": the number of languages chosen decides.
  No separate mode toggle.

| Languages chosen | What happens |
|---|---|
| None (default) | The model detects any language it knows. Same as "Auto-detect" today. |
| One | That language is forced. Most accurate for short dictations. Same as picking a language today. |
| Two or more | The model detects among its languages; the choice drives the model recommendation and the coverage warning. Phase 4 narrows detection to the chosen ones if the spike succeeds. |

## 2. What the code does today (checked 2026-12-31)

- Spoken language is `settings.language`: `auto` or one code. One dropdown in Settings >
  Voice Model, visible only for Qwen3-ASR and Cohere Nano (`supportsLanguageHint`).
  Parakeet cannot be told a language; it always detects among its 25.
- The UI language is NOT what drives transcription. Its only use: when Qwen3-ASR's
  auto-detect returns nothing, the retry uses Chinese if the UI is Chinese, else English
  (`qwen3_asr/mod.rs::auto_detect_fallback_language`). That is the binding to remove.
- The automatic model pick reads the OS locale (`model_selector.rs::system_locale_group`),
  never the UI language.
- Problems found:
  - The dropdown offers 15 languages with English-only labels. Qwen3-ASR knows about 30;
    Thai, Hindi, Turkish and others cannot be chosen.
  - A German, French or Polish system with a 4 GB+ GPU is given Qwen3-ASR, although
    Parakeet covers those languages and is far faster (58 ms against 950 ms on a 4.4 s
    clip, BENCHMARKS.md). Phase 3 fixes it.
  - Models list their languages as free text only (`languagesFull`), so nothing can filter
    on them. The picker has one coarse "Eastern languages" checkbox.
  - No model can be told "only these two languages". Nano takes one language or none;
    Qwen3-ASR the same. Mixing languages inside one sentence is weak on Nano (Cohere:
    14.9% error against 7.1% for their large model) and better on Qwen3-ASR for
    English/Chinese. The UI must not promise more than that.

## 3. UI

### 3.1 Settings > Language

```
LANGUAGE
UI Language          [ English                v ]
Spoken Languages     [ English x ] [ 中文 x ] [ + Add ]              (?)
                     Detects any language when empty.
```

- The section is named "Language" with a "UI Language" row (done 2026-12-31); this row
  goes directly under it. Chips were approved by the user on 2026-12-31.
- Chips with a searchable add list, names from `Intl.DisplayNames` in the UI language plus
  the native name ("Japanese (日本語)"). No hand-written language name tables.
- The add list shows every language any installed-or-downloadable model knows, the current
  model's first. A language the current model lacks is marked, not hidden.
- Under the chips, one line that changes with the state:
  - none: "Detects any language the model knows."
  - one: "Always transcribes as Japanese."
  - several: "Detects English and 中文."
  - a chosen language the model lacks: amber "Parakeet does not know Japanese.
    [Choose a model]" (opens the picker with the filter set).
- The old dropdown in Voice Model is removed; the Chinese script control stays there.
  Settings search: `spoken, speak, dictation language, bilingual, multilingual, mixed,
  code-switching` in all three locales.
- Not offered: a "same as app language" option. It ties two unrelated choices together (a
  person can prefer an English UI and dictate Chinese). Instead, a new install pre-fills the
  chips from the OS locale and the installed keyboards (`languages::system_locales`), and
  the user can remove them. Existing installs are not touched.

### 3.2 Model picker

Replaces the two checkboxes ("Hide incompatible", "Eastern languages"):

```
Languages [ English, 中文  v ]    Hardware [ This PC: RTX 5080, 16 GB  v ]
```

- **Languages**: multi-check popover, pre-filled from "Spoken Languages". Changing it
  here is a temporary view filter and does not change the setting.
- **Hardware**: "This PC (detected)" by default, or "Show all". On a Mac the label is the
  chip and memory.
- With only four voice models, hiding rows makes the list look broken. So matching models
  stay on top, and the rest move under a collapsed line that says why:
  "2 more do not cover 中文" / "1 more needs a 6 GB GPU". No empty state is possible.
- Each row shows coverage of the chosen languages ("English, 中文" with a check, or
  "No 中文"), and the Recommended badge goes to the fastest model that covers all of them
  on this hardware.
- Deliberately no further filters (size, speed, features). Four rows do not need them;
  revisit if the list passes about eight.

## 4. Phases

Each phase is shippable alone and keeps all checks green.

**Phase 1: language data (no visible change)**
- `languageCodes: string[]` on `ModelDefinition` for every voice model; derive
  `supportsEasternLanguages` and the displayed list from it. A test checks the codes
  against the backend (Nano's `knows_language` slots, Qwen3's `normalize_language`).
- `src/lib/utils/languageNames.ts`: names via `Intl.DisplayNames`. Replaces
  `availableLanguages` in `types/settings.ts`.

**Phase 2: the setting**
- New key `spoken_languages: string[]` (default empty). `language` stays in the file and
  is kept in step (one language -> that code, otherwise `auto`), so nothing that reads the
  old key breaks and no ADR is needed. Migration: a non-`auto` `language` becomes a
  one-entry list. Check the CLI and the MCP server for readers of `language` first.
- Backend: one helper, `settings.spoken_language_hint() -> Option<code>` (Some only for
  exactly one language), used by Qwen3-ASR, Nano and `convert_chinese_script` (skip
  conversion when Japanese is chosen and Chinese is not).
- Qwen3-ASR's empty-result retry tries the chosen languages in order, then the OS locale,
  then English. The UI language is no longer read by any transcription code.
- UI from 3.1, three locales, settings search keywords.

**Phase 3: picker filters and recommendation**
- UI from 3.2. `modelCompatibility.ts` gains `coversLanguages(model, codes)` and
  `recommendModel(models, codes, hardware)`.
- One rule for the recommendation, used by first-run detection and the picker: the fastest
  model that covers every chosen language and fits the hardware, in the order Parakeet,
  Nano, Qwen3-ASR, Parakeet Lite. With no languages chosen, the OS locale stands in. This
  replaces `LocaleGroup` in `model_selector.rs` and fixes the European-system pick.
- Decided 2026-12-31: the rule picks Nano on a Mac too, assumed from the other models'
  Mac numbers, not measured (note on `NANO_IS_MEASURED`). Still open: Nano below a 4 GB GPU.
  Original question: Nano below a 4 GB GPU and on a Mac. Needs one measurement
  on a weaker PC and one on a Mac before the rule may pick it there.

**Phase 4 (spike first, may be dropped): detect only among the chosen languages**
- Qwen3-ASR writes `language X` before the text in auto mode; limiting that step to the
  chosen languages looks feasible. Nano never reports its detected language, so it may
  need one short decoder pass per candidate language and a score comparison.
- Spike: measure accuracy and added time on mixed English/Chinese clips. Ship only if it
  clearly beats plain auto-detect. Until then the "several" state means plain auto-detect,
  and the UI wording in 3.1 already matches that.

## 5. Tests and checks

- Unit: migration both ways, `spoken_language_hint`, coverage and recommendation tables,
  locale parity, settings search guard.
- Browser tests with the mocked backend: chips add/remove, warning and its link, picker
  groups, pre-fill from the setting.
- Real app: one language forced, two languages on Nano and Qwen3-ASR with an
  English/Chinese clip, Parakeet with Japanese chosen shows the warning.
- CHANGELOG: one `### Added` bullet for the setting and filters, one `### Fixed` for the
  European-system model pick.
