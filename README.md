<p align="center">
  <img src="docs/images/logo.svg" alt="RAGit" width="440">
</p>

<p align="center">
  <b>On-device retrieval-augmented generation for your own files.</b><br>
  Pick a local model, check it fits your machine, download it, index a folder, ask questions.<br>
  Your documents and prompts stay on your computer.
</p>

<p align="center">
  <a href="https://github.com/omarjson/RAGit/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/omarjson/RAGit/actions/workflows/ci.yml/badge.svg?branch=main"></a>
  <a href="./LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-3b82f6.svg"></a>
  <a href="https://v2.tauri.app"><img alt="Tauri v2" src="https://img.shields.io/badge/Tauri-v2-24C8DB"></a>
  <a href="https://github.com/ggml-org/llama.cpp"><img alt="llama.cpp" src="https://img.shields.io/badge/inference-llama.cpp-F0B429"></a>
  <img alt="Platforms" src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-8B8DA6">
</p>

---

RAGit is a desktop application (Tauri v2 + React + Rust) that runs a language model
locally through **llama.cpp** and answers questions over **your own documents**. It is
not a chat wrapper around an API: the model, the embeddings, the vector index and the
database all live on your machine.

Most local-model tools stop at "chat with a model". RAGit is built around the part that
matters for real documents — **getting the right passages into the prompt** — with a
five-level indexing pipeline, hybrid vector + keyword search, and citations you can
check.

![Interface mockup: chat with cited sources on the left, index controls and file list on the right](docs/images/ui-mockup.svg)

*Interface mockup: the layout, palette and states mirror the shipped components in
`src/components`.*

## Why it exists

- **Know before you download.** Every model in the catalog is checked against your
  detected VRAM and RAM (fits / tight / too big) before you spend bandwidth.
- **Index once, ask many times.** Indexing is out of band, resumable, and persisted per
  file, so a closed laptop does not mean starting over.
- **Answers that point at a page.** Retrieved chunks are labelled `file#chunk` and the
  model is instructed to cite them.

## Features

| | What it does |
|---|---|
| **Model Hub** | Curated GGUF catalog with per-quant sizes and fitness, plus live Hugging Face search that resolves the real file name before downloading. Downloads report live progress; the engine binary is SHA-256 verified (model digests are not checked yet). |
| **Verified engine** | `llama-server` is downloaded once per platform from a pinned release and checked against a pinned SHA-256 before it is executed. |
| **Library** | Add folders or drop files. Text, PDF, Office, EPUB, HTML, images, audio and video all enter the same pipeline. |
| **Indexing engine** | Five cumulative depths, background execution, pause / resume / cancel, per-file cursor, crash recovery, optional auto-reindex. |
| **Hybrid retrieval** | zvec in-process index: dense vectors (HNSW) and full-text search combined with reciprocal-rank fusion, plus an optional lexical rerank pass. |
| **Cited chat** | Streaming answers over the retrieved context, with the source list. RAG refuses to run without an embed model rather than answering from nothing. |
| **Dual mode** | Local (`127.0.0.1`) or Team Mode on your LAN with Argon2 passwords, HMAC sessions and admin / editor / viewer roles. |
| **Import / export** | A library is a JSON file of files, chunks and metadata; importing re-embeds with the running model. |

## Quick start

Prerequisites: **Node.js 20+**, a **Rust stable** toolchain (MSVC on Windows), and the
usual Tauri system libraries. Optional for media: `ffmpeg`, `whisper-cli`, `pdftotext`.

```bash
npm install
npm run tauri dev          # development
npm run tauri build        # installers: nsis/msi, dmg, deb/rpm/AppImage
```

### First run, in five steps

1. **Models** → pick a quant marked *fits*, **Download**, then **Launch**.
   Choose an `embed` model in the same row too — RAG needs one.
2. **Indexing** → **Index Folder**, pick a depth (L1 is fastest, L4 is the useful
   default, L5 adds entities), watch progress.
3. **Chat** → enable **RAG mode**, ask. Answers list `[n] (file#chunk)` sources.
4. **Settings** → tune GPU layers and context size (the value is passed to the engine).
5. *(Optional)* **Team** → **Start Team Server**, register the first account (it becomes
   admin), share the address on your LAN.

## How it works

![Architecture: React UI, Tauri IPC, Rust core, llama-server, SQLite and zvec](docs/images/architecture.svg)

The UI talks to Rust over Tauri commands and channels; nothing is exposed to a browser
context. Two `llama-server` processes can run side by side — chat and embeddings on
separate ports — so indexing never blocks a conversation. Metadata lives in SQLite;
vectors live in zvec.

### Indexing depth

![Five indexing levels from raw chunking to entities](docs/images/indexing-levels.svg)

| Level | Adds | Needs the engine | Good for |
|------:|------|:----------------:|----------|
| L1 | Raw sliding-window chunks | no | quick keyword-only experiments |
| L2 | Heading/section structure kept per chunk | no | manuals, notes, source code |
| L3 | One-sentence summary per chunk | chat model | long prose, transcripts |
| L4 | Dense embeddings, stored in zvec | embed model | everyday semantic search |
| L5 | Entities and keywords appended | chat model | names, contracts, dense jargon |

Levels are cumulative and degrade gracefully: with no engine, indexing stops at L2 and
says so.

### Retrieval

![Retrieval flow: question, embedding, hybrid search, context, cited answer](docs/images/retrieval-flow.svg)

## Supported files

| Group | Extensions | Notes |
|-------|------------|-------|
| Text & code | `txt md markdown rs ts tsx js jsx py c cpp h hpp go java cs php rb sql json toml yaml yml sh bat csv` | read directly, no external tool |
| Documents | `pdf` | via `pdftotext` when installed |
| Office / EPUB / HTML | `docx xlsx pptx epub html htm` | pure Rust (zip + XML), works offline |
| Images | `png jpg jpeg webp gif` | described by a vision model (`mmproj` wiring is on the roadmap) |
| Audio | `mp3 wav m4a ogg flac` | transcribed with `whisper-cli` if present |
| Video | `mp4 mkv mov webm avi` | frames via `ffmpeg`, described by the vision model |

Files whose parser or tool is unavailable are skipped with an error, never silently
indexed as empty.

## Models

Sizes are the real single-file GGUFs the catalog downloads (GiB, Q4_K_M where listed).
The catalog lives in [`catalog/models.yaml`](./catalog/models.yaml).

| Model | Params | Q4_K_M | Context | Modalities |
|-------|-------:|-------:|--------:|------------|
| Qwen2.5-0.5B-Instruct | 0.5B | 0.46 | 32k | text |
| Qwen2.5-3B-Instruct | 3B | 1.96 | 32k | text |
| Qwen3-4B | 4B | 2.33 | 32k | text |
| Qwen3-8B | 8B | 4.68 | 32k | text |
| Qwen3-14B | 14B | 8.38 | 32k | text |
| Llama-3.2-3B-Instruct | 3B | 1.88 | 131k | text |
| Gemma-3-4B-IT | 4B | 2.32 | 131k | text, vision |
| Qwen3-VL-8B-Instruct | 8B | 4.68 | 32k | text, vision |
| Nomic Embed Text v1.5 | 137M | 0.08 | 8k | embeddings |
| EmbeddingGemma-300M | 300M | 0.31 | 2k | embeddings |

**Fitness rule** (`catalog.rs`): reserve 2 GiB for the OS. With a GPU, **fits** when the
quant is at most half of VRAM, **tight** up to full VRAM, and **tight** again up to
RAM−2 GiB (it will spill to CPU). Without a GPU, the same split is applied to RAM.
KV-cache growth with context is not included, so *tight* means "try it".

## Measured data

Taken from the project's own CI run
([48763523411](https://github.com/omarjson/RAGit/actions/runs/48763523411), commit
`0f4c41e`, 2026-12-11, `ubuntu-latest`):

![Measured CI stage durations](docs/images/ci-timings.svg)

| Stage | Time |
|-------|-----:|
| `npm run build` (tsc + vite) | 17 s |
| `cargo check` | 55 s |
| `cargo test --lib` (15 tests) | 102 s |
| `tauri build --bundles deb` | 342 s |

A released `.deb` contains `ragit` at **18.3 MiB** and `libzvec_c_api.so` at **55.5 MiB**
— 73.8 MiB uncompressed in total. CI extracts the package and fails unless `ldd`
resolves that library from the installed layout.

Model throughput is hardware-specific and is therefore measured, not claimed:
`scripts/bench-ragit.mjs` reads llama.cpp's own `timings` and prints a row. The
methodology, the test inventory and a table to fill in are in
[`docs/BENCHMARKS.md`](./docs/BENCHMARKS.md).

## How it compares

Different tools solve different halves of the problem. This is what each project
documents today (December 2026) — check their sites, they move fast.

| Project | Form | Local inference | Document RAG built in | Multi-user | Open source |
|---------|------|:---------------:|:--------------------:|:----------:|:-----------:|
| **RAGit** | Desktop (Tauri) | Yes — llama.cpp | **Yes** — 5-level index, hybrid search, citations | Yes — LAN Team Mode with RBAC | MIT |
| **Ollama** | Runtime + CLI/API | Yes | No — model runner; pair it with a UI | No | Yes |
| **LM Studio** | Desktop | Yes — MLX + llama.cpp | Not documented on its site | No | No (free, proprietary) |
| **AnythingLLM** | Desktop + Docker | Yes | Yes — document knowledge | Yes, self-hosted | Yes (MIT) |
| **Open WebUI** | Self-hosted web app | Through Ollama / OpenAI-compatible | Yes — RAG tools | Yes — SSO, RBAC | Yes |
| **Jan** | Desktop | Yes | Not documented on its site | No | Yes |

**Choose RAGit when** you want a native desktop app with the retrieval pipeline as a
first-class feature — depth control, pause/resume indexing, citations, and an honest
hardware check before a 5 GB download.

**Choose something else when** you want a model *server* to build on (Ollama), a
polished agent for writing and code (LM Studio), a team knowledge product with meeting
capture and web search (AnythingLLM), or a browser-accessible platform for a whole
organisation (Open WebUI). Those are good tools; RAGit is deliberately narrower.

Per-project notes, sources and an evaluation protocol: [`docs/COMPARISON.md`](./docs/COMPARISON.md).

## Use cases

- **Contract and policy review.** Index a folder of agreements at L5, ask "which
  clauses allow early termination?", check the cited `file#chunk` lines.
- **Air-gapped and regulated work.** Local Mode plus on-disk models means documents and
  prompts never leave the machine; no account, no cloud key.
- **Internal help desk.** One workstation runs Team Mode; colleagues open the LAN
  address, admins grant per-library roles, viewers can only query.
- **Research notes.** A Zotero-style export of PDFs and EPUBs becomes a searchable
  library with section-aware chunks.
- **Codebase Q&A.** Index a repository at L2; structure-aware chunks keep file paths and
  headings attached to the code they describe.
- **Study material.** Lecture transcripts and slide decks at L3 so summaries sit next to
  the passages they came from.
- **Handover and audits.** Export a library to JSON, import it elsewhere, and re-embed
  with whatever model that machine runs.

## Security and privacy

- **Local Mode** binds `127.0.0.1`. Inference, indexing and storage are local; the only
  network use is model search and download from Hugging Face, plus the pinned
  `llama.cpp` release, whose archive is SHA-256 verified before it runs.
- **Team Mode** binds `0.0.0.0:11436` by design and has **no TLS**: passwords are
  Argon2-hashed, sessions are HMAC-signed, and the signing key is written `0600` on
  Unix. Use a trusted network or a TLS reverse proxy.
- The webview runs under a Content-Security-Policy; the Tauri shell plugin is not
  installed and no shell or filesystem capability is exposed to the frontend.
- The first account registered in Team Mode becomes admin — start the server on a
  machine you control and register it before sharing the address.

See [SECURITY.md](./SECURITY.md) for reporting a vulnerability.

## Project layout

```
src/                     React UI (Model Hub, Library, Indexing, Chat, Settings, Team)
src-tauri/src/
  hardware.rs            GPU/VRAM/CPU detection (nvidia-smi, /sys, sysctl, WMI)
  catalog.rs             catalog, fitness, Hugging Face search and file resolution
  download.rs            downloads with progress and SHA-256 events
  engine.rs              llama-server lifecycle, verified binary, speed measurement
  chat.rs                streaming completions (SSE, line by line)
  team.rs                Axum server, Argon2 auth, HMAC sessions, RBAC
  rag/                   parse · media · vision · embed · store · vector_db · indexer · export
catalog/models.yaml      curated model catalog
docs/MODERNIZATION.md    upstream review, defects fixed, roadmap
docs/BENCHMARKS.md       what was measured, how to measure your machine
scripts/                 icon generator, benchmark harness, bundle staging
```

## Verify your build

```bash
npm run build                       # typecheck + bundle the frontend
cd src-tauri && cargo test --lib    # 15 unit tests
cd src-tauri && cargo check
```

CI runs those three gates on every push. It also builds the Linux `.deb`, extracts it
and fails if the installed layout cannot resolve the zvec shared library. Windows,
macOS and Linux installers build on a `v*` tag, or from **Actions → CI → Run workflow**
without tagging.

## Roadmap

Already done, known gaps and ranked next steps are in
[`docs/MODERNIZATION.md`](./docs/MODERNIZATION.md). The honest headline: vision needs
`mmproj` wired through the engine, "rerank" is lexical today (a cross-encoder via
`/v1/rerank` is the next quality step), chat has no cancel button yet, and Team Mode
needs TLS or a proxy for anything beyond a trusted LAN.

## Contributing

See [CONTRIBUTING.md](./CONTRIBUTING.md). Issues and PRs are welcome — hardware reports
with a filled-in benchmark row are especially useful.

## License

[MIT](./LICENSE).

Built on the shoulders of [llama.cpp](https://github.com/ggml-org/llama.cpp),
[Tauri](https://v2.tauri.app), [zvec](https://github.com/zvec-ai/zvec-rust) and the
Hugging Face model community.
