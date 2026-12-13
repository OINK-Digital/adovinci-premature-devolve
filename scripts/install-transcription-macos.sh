#!/bin/bash
# Install the same pinned English model as the Windows installer.
set -euo pipefail
export PATH="/opt/homebrew/bin:/usr/local/bin:$PATH"
if ! command -v whisper-cli >/dev/null; then
    command -v brew >/dev/null || { echo "Install whisper-cli or Homebrew first." >&2; exit 1; }
    brew install whisper-cpp
fi
command -v whisper-cli >/dev/null
root="$HOME/.local/share/adovinci/speech"
mkdir -p "$root"
model="$root/ggml-base.en.bin"
sha=a03779c86df3323075f5e796cb2ce5029f00ec8869eee3fdfb897afe36c6d002
verify() { printf '%s  %s\n' "$sha" "$1" | shasum -a 256 -c -; }
if [[ ! -e "$model" ]]; then
    tmp=$(mktemp "$root/download.XXXXXX")
    trap 'rm -f "$tmp"' EXIT
    curl --fail --location --retry 2 -o "$tmp" 'https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-base.en.bin'
    verify "$tmp"
    mv -n "$tmp" "$model"
fi
verify "$model"
echo "Installed English speech recognition in $root"
