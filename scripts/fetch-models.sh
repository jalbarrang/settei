#!/bin/sh
# Download the models Peel uses into models/ and check every file's SHA-256.
#   scripts/fetch-models.sh
# Sources (pinned revisions, official uploads only):
#   i-See-through v0.1.0  huggingface.co/Takenoko12345678/i-See-through   (Open RAIL++-M / Open RAIL-M
#                         use restrictions: read models/i-see-through/MODEL_CARD.md and NOTICE)
#   SAM 2.1 Hiera-Tiny    huggingface.co/vietanhdev/segment-anything-2.1-onnx-models  (Apache 2.0)
set -eu
cd "$(dirname "$0")/.."
ST=https://huggingface.co/Takenoko12345678/i-See-through/resolve/8555cb3be880001cb3c8535cb02bdb3fd1c6dbb0
SAM=https://huggingface.co/vietanhdev/segment-anything-2.1-onnx-models/resolve/6a3ac868340a3196a349050a6efae22a5acc0330/sam2.1_hiera_tiny_20260221.zip
SAM_SHA=c602cb3f6fd297312a415f885f0df3f0eef9fbb334b069c9d30e828f2ae7c69a

# get URL FILE [SHA256]: download once, then check the hash when one is given.
get() {
  if [ ! -f "$2" ]; then
    curl -fL --retry 3 -o "$2.part" "$1"
    mv "$2.part" "$2"
  fi
  if [ -n "${3:-}" ]; then
    echo "$3  $2" | shasum -a 256 -c - >/dev/null || { echo "SHA-256 mismatch: $2 (delete it and run again)"; exit 1; }
  fi
}

mkdir -p models/i-see-through models/sam21-tiny
get "$ST/body.onnx"    models/i-see-through/body.onnx    6b6c7c205e12a96a1f5e37daf88420f25ec79ee1db105302bf1afd758aa45dde
get "$ST/head.onnx"    models/i-see-through/head.onnx    bc02f7d2f9c4d23ff9963aec390febc75a246a7cae7f34008fa46f97f9fa522f
get "$ST/refiner.onnx" models/i-see-through/refiner.onnx f2fb9c1791ded63cf248fab59f8c43a5fe9bd284a582ae215c7386a847c3253a
for f in MANIFEST.json MODEL_CARD.md NOTICE LICENSE; do get "$ST/$f" "models/i-see-through/$f"; done

if [ ! -f models/sam21-tiny/sam2.1_hiera_tiny.decoder.onnx ]; then
  tmp=$(mktemp -d)
  get "$SAM" "$tmp/sam.zip" "$SAM_SHA"
  unzip -q "$tmp/sam.zip" -d "$tmp/x"
  find "$tmp/x" -name 'sam2.1_hiera_tiny.*.onnx' -exec mv {} models/sam21-tiny/ \;
  rm -rf "$tmp"
fi
echo "models ready in $(pwd)/models"
