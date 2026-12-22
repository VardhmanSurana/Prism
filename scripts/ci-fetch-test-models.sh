#!/usr/bin/env bash
# Downloads the ONNX models/tokenizer that a handful of backend_rust tests
# need to pass (face_engine, siglip, segmentation). ~1.3 GB total -- wrap
# the call to this script in an actions/cache step keyed on a stable name
# (see release.yml/ci.yml) so repeat CI runs don't re-download it every time.
#
# Paths and URLs copied verbatim from the model registry entries in
# backend_rust/src/services/model_manager.rs (ids: siglip2, face_id) and
# the background-removal pack in packs.rs/model_manager.rs (isnet-general-use),
# so this script and that registry describe the same files on purpose.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../backend_rust"

fetch() {
  local url="$1" dest="$2"
  if [ -s "$dest" ]; then
    echo "Already present (cache hit): $dest"
    return 0
  fi
  echo "Downloading: $dest"
  mkdir -p "$(dirname "$dest")"
  curl -fsSL --retry 3 --retry-delay 5 -o "$dest" "$url"
}

# SigLIP 2 (vision/text models + tokenizer) -- needed by services::siglip tests
fetch "https://huggingface.co/onnx-community/siglip2-base-patch16-224-ONNX/resolve/main/onnx/vision_model.onnx" \
  models/llm/siglip2_image.onnx
fetch "https://huggingface.co/onnx-community/siglip2-base-patch16-224-ONNX/resolve/main/onnx/text_model_q4.onnx" \
  models/llm/siglip2_text.onnx
fetch "https://huggingface.co/onnx-community/siglip2-base-patch16-224-ONNX/resolve/main/tokenizer.json" \
  models/llm/tokenizer.json

# SCRFD detector + ArcFace embedder -- needed by services::face_engine tests
fetch "https://huggingface.co/deepghs/insightface/resolve/main/buffalo_l/det_10g.onnx" \
  models/face/scrfd_500m_kps.onnx
fetch "https://huggingface.co/deepghs/insightface/resolve/main/buffalo_l/w600k_r50.onnx" \
  models/face/w600k_mbf.onnx

# isnet-general-use -- needed by services::segmentation's matting test
fetch "https://github.com/danielgatis/rembg/releases/download/v0.0.0/isnet-general-use.onnx" \
  models/packs/background-removal/isnet_general_use.onnx

echo "All test-dependency models present."
du -sh models/ 2>/dev/null || true
