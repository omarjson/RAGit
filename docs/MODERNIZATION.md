# Modernization review — RAGit

A study of how the project is implemented, what it was pinned to, what was broken,
and what to do next. Written after reading every module and checking the upstream
projects it depends on (llama.cpp, Hugging Face GGUF repos, zvec-rust, Tauri v2)
against their current releases.

## 1. What was verified against upstream

| Area | What the code assumed | What upstream says now |
|------|----------------------|----------------------|
| llama.cpp release | Build `b10066`, assets named `bin-linux-x64.zip`, `bin-osx-arm64.zip` | Assets are `bin-ubuntu-x64.tar.gz`, `bin-macos-arm64.tar.gz`, `bin-win-cpu-x64.zip`. Nightly `b12977` and release `v1.1.1` exist. |
| Server flags | `-m -ngl -c --alias --embedding` | Still valid. `--embedding` **restricts** a server to embeddings, so it must not be passed to the chat server. `--mmproj` is required for vision; `--reranking` enables `/v1/rerank`. |
| Speed reporting | Estimate tok/s from output length | `/v1/chat/completions` returns `timings.predicted_per_second`; estimation is only a fallback. |
| GGUF naming | `Qwen2.5-7B-Instruct-Q4_K_M.gguf` | Files are lowercase, e.g. `qwen2.5-7b-instruct-q4_k_m.gguf`; models ≥7B are **split** into `…-00001-of-00002.gguf` shards and cannot be fetched as one file. |
| Embeddings / rerank | Chat server with `--embedding` | Dedicated embedding server; cross-encoder reranking is available through `/v1/rerank` on a reranker model. |
| Tauri commands | Sync `fn` for work that does HTTP | Sync commands run on the main thread; `#[tauri::command(async)]` runs them on the runtime (tauri-macros docs). |
| Tauri CSP | `"csp": null` (disabled) | A CSP is supported and recommended; it is the webview's XSS backstop. |
| zvec | `insert`, `query`, `multi_query`, `flush`, `optimize` | API confirmed; `upsert` and `delete_by_filter` also exist and are the right calls for re-indexing. |

## 2. Defects found and fixed

### Round 1 — what made the app work at all

1. **Engine binary could not be downloaded off Windows.** Old asset names 404 on
   Linux/macOS; only `llama-server` was extracted, so its DLLs/dylibs were missing
   on Windows. Now: per-platform asset table, `.zip` *and* `.tar.gz` extraction,
   every file extracted, executables marked `+x`.
2. **Engine binary was downloaded and executed unverified.** Each pinned archive now
   has a SHA-256 from the release metadata; an archive without a digest is refused.
3. **Chat server was launched with `--embedding`.** That restricts llama-server to
   embeddings; chat completions then fail. Removed for the chat server, kept for the
   embedding server.
4. **Query and index embeddings could come from different models.** Retrieval fell
   back to the chat port while indexing could use the embed port. Retrieval now
   requires the embed model.
5. **`set_user_role` updated the wrong column** (`params![user_id, role]` bound to
   `role = ?, id = ?`).
6. **Re-indexing duplicated chunks** (SQLite rows kept, zvec `insert` collided on
   the primary key). Now `upsert` plus a delete of the old rows.
7. **`chunk_text` could panic or hang** (byte slicing multi-byte text; infinite
   loop when `overlap >= chunk_size`). Now character-based with a guaranteed step.
8. **`build.rs` copied the zvec library to `<repo>/target`** instead of
   `src-tauri/target`, so it could not be found at runtime. Now `OUT_DIR`-derived.
9. **Chat "streaming" buffered the whole reply** (`resp.text()` first).
10. **Blocking work on the main thread** froze the window (`start_engine`,
    `chat_stream`, `download_model`, `index_library`, `rag_chat`, export/import,
    `detect_hardware`, `list_models`, `search_hf_models`).
11. **Catalog entries downloaded 404s**: real single-file names and sizes, `file`
    per quant, `BTreeMap` for stable defaults, Qwen3 replacing split Qwen2.5.
12. **CSP disabled**; **key file world-readable**; **4-character passwords**.

### Round 2 — what kept it from behaving

13. **llama-server deadlocked once it logged enough.** Its stdout/stderr were
    piped and never read, so the pipe filled and the child blocked; the engine then
    appeared to hang with no error. Both pipes are now drained to the app log.
14. **"Auto-reindex" could not be turned off**, and enabling it twice started two
    loops. Each library now has one loop with a stop flag, which `disable` sets.
15. **Two index jobs on one library lost the first job's controls.** The job map was
    overwritten, so pause/cancel reached only the newer job. A second job is now
    refused.
16. **Resuming skipped one file too many** (`drain(..pos)` also dropped the cursor
    file, or an unrelated file when the cursor had been deleted).
17. **Video indexing described the whole temp directory.** ffmpeg wrote to a
    pattern without a counter, and every file in `%TEMP%` was sent to the vision
    model. Frames now go into a private directory and only its frames are used.
18. **GPU detection was Windows-only** despite being documented as cross-platform,
    so every non-Windows machine got "too big" fitness decisions. Now `nvidia-smi`
    on all platforms, `/sys/class/drm` for AMD on Linux, `sysctl` for Apple GPUs,
    and WMI only as the Windows fallback.
19. **Timelines were unbounded.** `rag_chat` sent the entire history into a fixed
    context window; it now keeps the latest turns, so long conversations stop
    failing with a server-side context error.

### Round 3 — dependency and setting hygiene

20. **`tauri-plugin-shell` was wired but never used** (Rust dependency, plugin
    registration, `shell:allow-open` capability and npm package). Removed: no code
    opened URLs, so the plugin only widened the attack surface.
21. **Unused `rand` dependency.** `uuid` and `argon2`'s `rand_core` bring their own
    RNG; the direct `rand` crate was never imported.
22. **Dead `greet` command and `active_model` state** removed; the frontend never
    invoked them.
23. **Search results carried a guessed file name** (`<Model>-Q4_K_M.gguf`) that
    404s. The field and `guess_default_file` are gone; downloads use the name
    Hugging Face reports.
24. **The Context size setting reached nothing.** `start_engine` hardcoded `-c 8192`,
    so the input in Settings had no effect; the value is now passed through.
25. **Node baseline**: `package.json` declares `engines.node >= 20`, matching the
    toolchain the CI and Vite build use.

### Round 4 — the native library's runtime path

26. **The app could not find `libzvec_c_api` after installation.** The library is
    linked dynamically and cargo configures no runtime search path, so a copied
    file was the only hope — and a build script cannot reliably see the download
    (build scripts are not ordered by library dependencies). Replaced with
    `zvec-rust-build::configure()`, the upstream helper: it emits the rpath
    (beside the executable, and a sibling `../lib` for the `bin/<exe>` +
    `lib/<shared lib>` deployment layout) and stages the library beside the built
    binary, which also lets `cargo test` run with no environment variables.
27. **CI now proves it rather than assuming it.** New `Rust (unit tests)` job runs
    `cargo test --lib`; new `Package (Linux deb)` job builds the deb, lists its
    contents, prints the binary's RPATH/RUNPATH and reports whether the zvec
    library is bundled.
28. **Action versions**: `actions/checkout` v7, `actions/setup-node` v7,
    `actions/cache` v6 — the previous ones ran on the deprecated Node 20 runtime.
29. **Oversized overlap**: an overlap at least the chunk size stepped one
    character at a time; a small window produced a chunk per character. Now it is
    treated as no overlap. The unit test that found it is in the suite.
30. **Dead in-Rust vector search removed** (`Store::search`, `RetrievedChunk`,
    `IndexStatus`, `add_file`, `add_chunk`, `ZvecPool::{set_dim, optimize,
    remove_collection}`): retrieval has run in zvec since Phase 4, so the cosine
    loop was dead weight with a misleading second code path.

### Round 5 — the installed app

31. **The `.deb` shipped without `libzvec_c_api`.** CI built the package and
    listed it: `usr/bin/ragit` only, with `RUNPATH $ORIGIN:$ORIGIN/../lib` — so an
    installed app would fail to start. `beforeBundleCommand` now stages the
    library (`scripts/stage-zvec-lib.mjs`), and the bundle config ships it to
    `/usr/lib` (deb, rpm), `Contents/lib` (macOS) and beside the executable
    (Windows). The packaging job now extracts the deb and fails unless `ldd`
    resolves `libzvec_c_api.so` through the installed layout.

## 3. How to verify

## 3. How to verify

```bash
npm run build                       # tsc + vite
cd src-tauri && cargo test --lib    # chunking, cosine, catalog, engine pinning
cd src-tauri && cargo check
```

Unit tests cover: character-safe chunking (multi-byte, pathological overlap),
section chunking, entity extraction, embedding blob round-trip, cosine edge cases,
catalog validity (every quant names a real single-file `.gguf` with a size, no
split shards), fitness classification, and that every downloadable llama.cpp asset
is pinned.

Manual matrix (needs a machine with a GPU and a model):

| Step | Expected |
|------|----------|
| Model Hub → download a Q4_K_M variant | Progress, SHA-256 event, `Finished`; file in the models dir |
| Launch model + an embed model | `/health` 200, `measuredTps` numeric from `timings` |
| Chat, no RAG | Tokens appear incrementally, window stays responsive |
| Index a folder at L4, then index it again | Chunks counted once, no duplicate hits |
| Ask in RAG mode | Answer with `[n] (file#chunk)` sources |
| `rag_chat` without an embed model | Clear error, not a silent empty context |
| Turn Auto-reindex on, then off | The loop stops; no duplicate loops after re-enabling |
| Index the same folder twice at once | Second click says a job is already running |
| Team Mode: register, login, change a role | Role actually changes in the user list |
| Index a video | Only its frames are described |
| Unsupported platform engine download | Error saying no build, no partial file |


## 4. Ideas, ranked

### P0 — correctness and trust (small, high value)

- **Ask llama.cpp for the model's real capabilities.** `GET /props` reports
  `modalities`, `chat_template`, `n_ctx`; use it instead of catalog guesses.
- **Context budgeting.** Count prompt tokens (`/tokenize`), trim retrieved context to
  the model's window, and surface truncation instead of an opaque server error.
- **Cancellation for chat.** `chat_stream` has no stop; add a `stop_chat` command
  that aborts the request (the SSE body is already streamed line by line).

### P1 — retrieval quality (medium)

- **Cross-encoder reranking.** The project calls lexical Jaccard "reranking"; a real
  reranker model via `--reranking` + `/v1/rerank` is a one-endpoint change and a
  large quality win.
- **Vision, properly.** `mmproj` is never passed to `llama-server`, so image
  indexing silently fails. Download `mmproj-*.gguf` alongside vision models and
  pass `--mmproj`; `rag/vision.rs` already sends the right request.
- **Chunk metadata in the context header.** Cite `path#chunk` with a stable
  document id, and let the UI link the source file.
- **Hybrid weights.** The vector/FTS blend is fixed at RRF k=60; expose it and
  tune per corpus.
- **Embedding dimension migration.** Collections are created once at a fixed
  dimension; switching embed models needs a re-index or a per-model collection name.

### P2 — platform and reach (larger)

- **macOS/Windows GPU backends.** Only CPU builds are downloaded. Add a backend
  choice (Vulkan/CUDA/Metal) mirroring the llama.cpp release assets.
- **TLS or a reverse proxy for Team Mode.** Tokens are bearer strings over plain
  HTTP; document a proxy setup or add `--ssl-cert-file`/`--ssl-key-file` to the
  engine-side proxy.
- **First-run bootstrap.** The first registrant becomes admin with no proof of
  ownership of the machine. Print a one-time setup token to the app log and require
  it.
- **Vendored model registry.** Fetch the HF tree listing (file sizes, mmproj) at
  catalog build time into `catalog/models.yaml` by CI, so the catalog cannot drift.
- **Test harness in CI against a tiny GGUF** (TinyStories-15M) to exercise
  index → retrieve → answer end to end.
- **Frontend tests.** No test runner today; add Vitest for the contexts and the
  chat reducer, which is where most logic lives.

## 5. Deliberately not changed

- **React 18 → 19, Vite 5 → 7, Tailwind 3 → 4.** These are majors and each
  needs a lockfile refresh (`npm install`) plus, for Tailwind 4, a new PostCSS
  plugin and `@import "tailwindcss"` instead of `@tailwind` directives. Doing it
  blind is how a working UI breaks; it belongs in one small branch with the
  Frontend job as the gate. Everything else here is already on current versions.
- **`Cargo.lock` / `package-lock.json` after dependency edits.** `cargo` and
  `npm install` regenerate them; a hand-edited lock is worse than a stale one.
  Run the build once locally and commit the refreshed locks.
- **zvec pin (`0.5.1`) and Tauri 2.0 pins.** Bumping them changes native build
  requirements across three OSes; do it in a branch with a passing release build.
- **The team server's session model.** Sessions are opaque HMAC-signed tokens plus
  a DB row; that is sound. Only the bootstrap and transport issues above need work.
- **`Team` and `Library` screens' inline styling.** Cosmetic; no behaviour risk.
