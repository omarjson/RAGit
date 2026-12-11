# Benchmarks

What this file contains, and what it deliberately does not:

- **Measured here:** build, test and packaging timings, artefact sizes, and the
  test suite, all taken from the project's own CI run.
- **Measured on your machine:** model throughput and retrieval latency. Those depend
  on your GPU, quant and corpus, so shipping a single number would be dishonest.
  `scripts/bench-ragit.mjs` measures them and prints a row you can paste back here.

## 1. CI timings

Source: GitHub Actions run [48763523411](https://github.com/omarjson/RAGit/actions/runs/48763523411),
commit `0f4c41e`, 2026-12-11, `ubuntu-latest` (GitHub-hosted, 4 vCPU class runner).

| Stage | Command | Time |
|-------|---------|-----:|
| Frontend build | `npm run build` (`tsc && vite build`) | **17 s** |
| Rust type-check | `cargo check` | **55 s** |
| Unit tests | `cargo test --lib` | **102 s** |
| Linux package | `tauri build --bundles deb` (release profile) | **342 s** |

![CI stage timings](images/ci-timings.svg)

The release compile dominates packaging; the deb itself is assembled in seconds.

## 2. Artefact composition (Linux x86_64, `.deb`)

Measured from the packaged archive (`dpkg-deb -c`):

| File | Bytes | Size |
|------|------:|-----:|
| `usr/bin/ragit` (app + webview glue + SQLite + Rust core) | 19,208,648 | 18.3 MiB |
| `usr/lib/libzvec_c_api.so` (vector index) | 58,225,312 | 55.5 MiB |
| icons + desktop entry | 1,526 | 1.5 KiB |
| **Total, uncompressed** | **77,435,486** | **73.8 MiB** |

The binary is small because Tauri uses the system webview instead of bundling a
browser engine. The zvec library is the single largest component and is what makes
hybrid search possible offline.

Runtime layout is verified, not assumed: the binary's `RUNPATH` is
`$ORIGIN:$ORIGIN/../lib`, and CI extracts the deb and runs `ldd` on the installed
binary, failing the build unless `libzvec_c_api.so => …/usr/lib/libzvec_c_api.so`
resolves.

## 3. Test suite

`cargo test --lib` runs 15 tests in about 1.5 s of execution (the rest is compile):

| Area | Tests |
|------|------:|
| Chunking: size, overlap, multi-byte text, pathological overlap, section titles | 6 |
| Entity extraction | 1 |
| Embedding blob round-trip, cosine edge cases | 4 |
| Catalog validity (real single-file GGUFs, no split shards, unique ids) | 1 |
| Hardware fitness classification | 1 |
| Engine asset pinning (every downloadable archive has a SHA-256) | 3 |

## 4. Model throughput

llama.cpp reports exact generation and prompt speeds in the `timings` object of
every completion. RAGit surfaces `predicted_per_second` as the "tok/s" figure in
Model Hub and Settings. There is no synthetic benchmark in the app; the number you
see is the number the engine reported.

To measure it reproducibly:

```bash
# 1. Launch a chat model (and an embed model) in the app, then:
node scripts/bench-ragit.mjs --chat-port 11435 --embed-port 11436
```

The script warms up once, runs three greedy completions of 128 tokens, reads
`timings.predicted_per_second`, times single and batched embedding calls, and prints
a Markdown row.

Record rows here as you measure them (keep the hardware with the number):

| Date | CPU / GPU | Model (quant) | Context | Gen tok/s | Prompt tok/s | Embed (1 / 32 texts) |
|------|-----------|---------------|--------:|----------:|-------------:|---------------------:|
| — | _fill in_ | | | | | |

Reported figures from other machines are not comparable unless the quant, context
size, GPU offload (`-ngl`) and prompt are the same.

## 5. Retrieval latency

Retrieval is two network-free steps plus one embedding call:

1. embed the question (`/v1/embeddings`, one short string);
2. zvec hybrid query (HNSW + FTS with RRF, top-k = 5);
3. optional lexical rerank over the top-k.

To time it end to end, index a corpus, then compare `time` around a `rag_chat`
round trip in the app versus a plain chat message; the difference is retrieval plus
the extra prompt tokens. For a precise breakdown, watch the engine log: llama.cpp
prints prompt evaluation time per request, which is where retrieved context shows
up.

Practical expectations:

- Retrieval cost grows with corpus size in the vector index, not with document count
  in SQLite.
- L3 (summaries) is the only indexing level that calls the model per chunk, so it is
  the slowest to build by an order of magnitude.
- Re-indexing skips files whose cursor is behind, and deletes a file's old chunks
  first, so re-running a job does not duplicate work or hits.

## 6. What the fitness estimate means

`catalog.rs` does not guess: it reserves 2 GiB for the OS, then compares the quant's
file size against detected VRAM and RAM.

| Detected VRAM | Rule |
|---------------|------|
| > 0 | ≤ VRAM/2 → **fits**; ≤ VRAM → **tight**; ≤ RAM−2 GiB → **tight** (spills to CPU); else **too big** |
| 0 (no GPU detected) | ≤ (RAM−2 GiB)/2 → **fits**; ≤ RAM−2 GiB → **tight**; else **too big** |

VRAM is read from `nvidia-smi`, AMD's `/sys/class/drm` counters, Apple's chip name
(no discrete VRAM: unified memory), or WMI on Windows. The estimate ignores KV-cache
growth with context size, so treat "tight" as "try it".

## 7. Reproducing all of this

```bash
npm run build                     # frontend gate
cd src-tauri && cargo test --lib  # 15 unit tests
cd src-tauri && cargo check
npm run tauri -- build --bundles deb   # package (Linux)
dpkg-deb -c src-tauri/target/release/bundle/deb/*.deb
objdump -p src-tauri/target/release/ragit | grep RUNPATH
```
