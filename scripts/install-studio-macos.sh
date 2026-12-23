#!/bin/bash
# Run from a checkout or from Contents/Resources/scripts in a Mac app.
set -euo pipefail
case "${1:-}" in
    ""|--model-only) ;;
    *) echo "Usage: bash $0 [--model-only]" >&2; exit 2 ;;
esac
root="$HOME/.adovinci"
file=rvm_mobilenetv3_fp32.onnx
model="$root/models/$file"
sha=88d4531297118f595bf2fd60f6f566aec2e559393802d1f436c380f0cbbd2828
verify() { [[ -f "$1" ]] && [[ "$(shasum -a 256 < "$1" | cut -d ' ' -f 1)" == "$sha" ]]; }
if [[ "${1:-}" != --model-only ]]; then
    python="$root/studio/bin/python3"
    if [[ ! -x "$python" ]]; then
        python3 -m venv "$root/studio"
    fi
    if ! "$python" -I -c 'import cv2, numpy, onnxruntime' 2>/dev/null; then
        "$python" -m pip install --upgrade pip
        "$python" -m pip install --only-binary=:all: numpy opencv-python-headless onnxruntime
    fi
fi
if ! verify "$model"; then
    mkdir -p "$root/models"
    tmp=$(mktemp "$root/models/rvm.XXXXXX")
    trap 'rm -f "$tmp"' EXIT
    echo "Downloading Robust Video Matting v1.0.0 from GitHub..."
    curl --fail --location --retry 2 --connect-timeout 15 --max-time 180 \
        --output "$tmp" "https://github.com/PeterL1n/RobustVideoMatting/releases/download/v1.0.0/$file"
    verify "$tmp" || { echo "Checksum mismatch. Model was not installed." >&2; exit 1; }
    mv -f "$tmp" "$model"
fi
echo "Verified $model"
if [[ "${1:-}" != --model-only ]]; then
    "$python" -I - "$model" <<'PY'
import sys
import cv2, numpy, onnxruntime
onnxruntime.InferenceSession(sys.argv[1], providers=["CPUExecutionProvider"])
print("Recording Studio dependencies ready. Reopen Recording Studio to refresh the model.")
PY
fi
