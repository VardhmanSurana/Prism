# AI Features

Prism includes optional AI-powered features for intelligent photo organization, search, and editing. All AI features run locally — no data is sent to external services.

## Overview

AI features are organized into three tiers:

<p align="center">
  <img src="diagrams/ai-engine-architecture.svg" alt="Prism AI Engine Architecture" width="100%" />
</p>

## In-process ML Models

### EmbeddingGemma 2 (Semantic Embeddings, preferred)
- **Model**: `embeddinggemma2` (downloaded under `models/llm/embeddinggemma2/`)
- **Purpose**: Unified text, image, multi-frame video, audio, and composed search embeddings
- **Dimensions**: 768-dim L2-normalized vectors
- **Usage**: Text-to-image search, similar photo discovery
- **Port**: None (runs in-process)

### SigLIP2 (Semantic Embeddings, fallback)
- **Model**: `onnx-community/siglip2-base-patch16-224-ONNX`
- **Purpose**: Generate semantic embeddings for similarity search when EmbeddingGemma 2 is not installed
- **Dimensions**: 768-dim L2-normalized vectors
- **Usage**: Text-to-image search, similar photo discovery
- **Port**: None (runs in-process)

The embedding dispatcher uses EmbeddingGemma 2 whenever its ONNX weights are installed and falls
back to SigLIP2 otherwise (`PRISM_EMBEDDING_MODEL` can force either).

**Capabilities:**
- Find photos by natural language description
- Discover visually similar images
- Group photos by visual content
- Power the "Explore" view recommendations

### face-id (Face Detection & Recognition)
- **Models**: SCRFD (detection) + ArcFace w600k (embeddings)
- **Primary detection model**: `scrfd_500m_kps.onnx` (falls back to `det_10g.onnx`)
- **Purpose**: Detect faces and generate recognition embeddings
- **Embeddings**: 512-d L2-normalized vectors
- **Usage**: People tagging, face clustering

**Capabilities:**
- Automatic face detection in photos
- Generate face embeddings for recognition
- Cluster similar faces together
- Power the "People" view

### BiSeNet (Face Parsing)
- **Model**: CelebAMask-HQ (19 classes)
- **Purpose**: Precise face region segmentation
- **Usage**: Portrait editing, face-aware adjustments

**Capabilities:**
- Skin/hair/eye separation
- Portrait mask generation
- Face-aware color grading

### SegFormer (Semantic Segmentation)
- **Model**: ADE20K-150 classes
- **Purpose**: Pixel-level scene understanding
- **Usage**: Background removal, object selection

**Capabilities:**
- Automatic background detection
- Subject segmentation
- Object selection for editing

### LaMa (Inpainting)
- **Model**: LaMa ONNX
- **Purpose**: Content-aware object removal
- **Usage**: Healing tool, object erasure

**Capabilities:**
- Remove unwanted objects
- Fill in removed areas naturally
- Preserve image context

### ONNX Matting & Background Removal
- **Engines & Weights**:
  - `isnet-general-use` (ISNet Universal Matting, 1024×1024, ~170 MB)
  - `birefnet-general` (Bilateral Reference Network, 1024×1024, ~200 MB)
  - `rmbg-1.4` (BRIA RMBG Studio Matting, 1024×1024, ~170 MB)
- **Purpose**: High-precision alpha matting for complex subjects (fine hair, transparency, foliage).
- **Usage**: Cutout tool, solid/gradient backdrops, custom scenic background replacement.
- **Delivery**: Bundled in-tree module (`frontend/components/plugins/ai-vision`); matting models download on demand, with no separate plugin install step.
- **Runtime**: Dynamic ONNX session pool with LRU RAM caching ($\le 2$ concurrent sessions in memory).


## Local LLM Services

### Local LLM Service (Port 9090)
- **Model**: Gemma 4 E4B (gguf) with the matching mmproj
- **Purpose**: Natural language photo search **and** image understanding/captioning
- **Usage**: AI assistant chat, semantic queries, auto-captioning, content analysis

A single llama-server process serves both agent chat and vision requests; there is no separate
vision port.

**Capabilities:**
- Understand natural language queries
- Search photos by description
- Answer questions about photo content
- Generate image descriptions and analyze image content
- Provide visual question answering

### OCR (In-Process PP-OCRv4)
- **Model**: PP-OCRv4 (detection + recognition + character dictionary)
- **Engine**: ONNX Runtime (in-process, tier-1 session)
- **Purpose**: Neural text detection & recognition from images
- **Usage**: Document scanning, receipts, signs, screenshots, and Text Actions overlay

**Capabilities:**
- Fast in-process neural detection and recognition (no external server required)
- Multi-line component decomposition and unclip boundary expansion
- Per-line normalized bounding boxes and confidence scoring
- Powers interactive Text Actions overlay (drag-select, copy plain/table, quick redaction)
- Automatic FTS5 search indexing and full-text keyword retrieval

## Background Processing Pipeline

### Background Pipeline

The background worker runs newly imported photos through a default pipeline of three stages:

<p align="center">
  <img src="diagrams/semantic-search-pipeline.svg" alt="Multimodal AI Processing and Vector Pipeline" width="100%" />
</p>

**Stage 1: SigLIP Embedding** (`siglip`)
- Generate semantic embedding
- Enable similarity search
- Power explore recommendations

**Stage 2: Face Detection** (`face`)
- Detect faces using SCRFD
- Generate face embeddings with ArcFace
- Store face data in database

**Stage 3: OCR** (`ocr_bbox`)
- Extract text from images
- Store text for full-text search
- Enable document detection

Captioning is a separate, opt-in pipeline (`vision`, `florence2`) that only runs for explicit
`ai_caption` jobs enqueued from Utilities. Auto-enhance is not a pipeline stage.

### Priority System

Each analyzer has a priority level (higher runs first):
- **OCR** (`ocr_bbox`): Priority 0
- **Florence-2** (`florence2`): Priority 90
- **Vision** (`vision`): Priority 100
- **Face**: Priority 200
- **SigLIP**: Priority 300

The system processes higher-priority analyzers first.

## Feature Flags

AI features can be enabled/disabled via capability toggles stored as `feature_<name>_enabled`
settings (default on when unset). The capability toggle endpoint is
`POST /api/v1/capabilities/:feature/toggle`:

```bash
# Enable/disable specific features
curl -X POST http://127.0.0.1:8269/api/v1/capabilities/ocr/toggle -d '{"enabled":true}'
curl -X POST http://127.0.0.1:8269/api/v1/capabilities/face_recognition/toggle -d '{"enabled":true}'
curl -X POST http://127.0.0.1:8269/api/v1/capabilities/semantic_search/toggle -d '{"enabled":true}'
```

Other capability names include `object_detection` and `magic_eraser`.

## Model Setup

### Required Models (In-process)

Download models to `backend_rust/models/`:

```
models/
├── llm/
│   ├── siglip2_image.onnx
│   ├── siglip2_text.onnx
│   └── tokenizer.json
├── face/
│   ├── scrfd_500m_kps.onnx   # SCRFD detection (det_10g.onnx is a fallback)
│   ├── w600k_mbf.onnx        # ArcFace embeddings
│   └── face_parsing.onnx     # Face parsing
├── segmentation/
│   └── semantic.onnx         # Semantic segmentation
└── inpainting/
    └── lama_fp32.onnx        # LaMa inpainting
```

### Optional LLM Service

For advanced AI features, run a single llama-server instance on port 9090:

```bash
llama-server \
  -m models/llm/gemma-4-E4B-it-qat-UD-Q4_K_XL.gguf \
  --mmproj models/llm/mmproj-BF16-E4B.gguf \
  --port 9090
```

## GPU Acceleration

### CUDA (NVIDIA)
```bash
export GPU_MODE=cuda
```

### Metal (Apple Silicon)
```bash
export GPU_MODE=metal
```

### CPU (Default)
```bash
export GPU_MODE=cpu
```

## Performance Considerations

### Memory Usage
- SigLIP2: ~500MB RAM
- Face-id: ~200MB RAM
- Segmentation: ~300MB RAM
- LaMa: ~100MB RAM

### Processing Speed
- **CPU**: ~2-5 seconds per photo (full pipeline)
- **GPU**: ~0.5-1 second per photo (full pipeline)

### Batch Processing
The background queue is driven by one scheduler loop that dispatches jobs in parallel:
- Up to `WORKER_CONCURRENCY` jobs at once (default 2, env-overridable, clamped to 1–8)
- Automatic retry on failure
- Individual stages can be paused from Utilities / the jobs API

## Troubleshooting

### Models Not Found
```
Error: SigLIP models or tokenizer not found
```

**Solution:** Download models to `backend_rust/models/llm/`

### GPU Not Available
```
Warning: CUDA not available, falling back to CPU
```

**Solution:** Install CUDA toolkit or use CPU mode

### Memory Issues
```
Error: Out of memory during inference
```

**Solution:** 
- Reduce concurrent workers
- Use smaller models
- Increase system memory

### LLM Services Not Running
```
Warning: Agent search unavailable
```

**Solution:** Start llama-server instances on configured ports
