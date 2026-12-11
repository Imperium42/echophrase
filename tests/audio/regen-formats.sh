#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
# SPDX-License-Identifier: MPL-2.0
#
# Regenerates the compressed-format decode fixtures in formats/ from
# test-1-2.wav. Needs a local ffmpeg; the outputs are committed because CI has
# none. Each file must stay under ~20 KB.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p formats
src=test-1-2.wav
ff() { ffmpeg -v error -y -i "$src" "$@"; }
ff -c:a libmp3lame -b:a 32k -ar 16000 formats/test-1-2.mp3
ff -c:a aac -b:a 32k formats/test-1-2.m4a
ff -c:a flac -ar 8000 -compression_level 12 formats/test-1-2.flac
ff -c:a libvorbis -q:a 0 -ar 16000 formats/test-1-2.ogg
ff -f lavfi -i color=c=black:s=64x64:r=5:d=2.04 -map 1:v -map 0:a -c:v mpeg4 -q:v 31 -c:a aac -b:a 32k -shortest formats/test-1-2.mp4 2>/dev/null \
  || ffmpeg -v error -y -f lavfi -i color=c=black:s=64x64:r=5:d=2.04 -i "$src" -c:v mpeg4 -q:v 31 -c:a aac -b:a 32k -shortest formats/test-1-2.mp4
# Truncated MP3 (first ~40% of the bytes): decodes partially, must not error.
head -c "$(( $(wc -c < formats/test-1-2.mp3) * 4 / 10 ))" formats/test-1-2.mp3 > formats/truncated.mp3
# Less common containers/codecs the decoder claims to support. Tiny sample rates
# keep each file small; these tests check decoding, not intelligibility.
ff -c:a pcm_s16be -ar 4000 -ac 1 formats/test-1-2.aiff
ff -c:a pcm_s16le -ar 4000 -ac 1 formats/test-1-2.caf
ff -c:a aac -b:a 32k formats/test-1-2.mkv
ff -c:a aac -b:a 32k -f adts formats/test-1-2.aac
ff -c:a adpcm_ms -ar 8000 -ac 1 formats/test-1-2-adpcm.wav
