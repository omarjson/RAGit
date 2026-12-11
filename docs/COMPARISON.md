# Comparison notes

The table in the [README](../README.md#how-it-compares) is a summary. This page records
what each project is, what it is good at, and where RAGit differs — so the comparison can
be checked instead of trusted.

**Method.** Each project's own site and documentation were read in December 2026. Features
move quickly; if a row here is out of date, open an issue with a link and it will be
corrected. "Not documented" means exactly that: the project's site did not claim it, which
is not proof the feature does not exist.

## At a glance

| Project | Form | Local inference | Document RAG built in | Multi-user | Open source |
|---------|------|:---------------:|:--------------------:|:----------:|:-----------:|
| RAGit | Desktop (Tauri) | llama.cpp | Yes: 5-level index, hybrid search, citations | Team Mode, LAN, RBAC | MIT |
| Ollama | Runtime + CLI/API | Yes | No document interface | No | Yes |
| LM Studio | Desktop | MLX + llama.cpp | Not documented | No | No (free, proprietary) |
| AnythingLLM | Desktop + Docker | Yes | Yes | Yes, self-hosted | Yes (MIT) |
| Open WebUI | Self-hosted web app | Via Ollama / OpenAI-compatible | Yes, RAG tools | Yes, SSO + RBAC | Yes |
| Jan | Desktop | Yes | Not documented | No | Yes |

## Per project

### Ollama — [ollama.com](https://ollama.com)

A model runtime: a daemon, a CLI and an HTTP API for pulling and serving open models,
locally or in the cloud. Its strength is breadth and ecosystem — model access, an API
that other tools speak, and integrations everywhere. It is a backend, not a document
product: there is no document library, indexing depth, citation view or user management
in the runtime itself.

**Use it** as the engine behind a UI, or when you want a standard local API.
**RAGit differs** by owning the whole loop (model, index, retrieval, citations) in one
desktop app instead of exposing a server to another tool.

### LM Studio — [lmstudio.ai](https://lmstudio.ai)

A polished, proprietary desktop app for local models (MLX and llama.cpp), with an agent
("Bionic") for writing, code and computer control, plus optional cloud with zero data
retention. Its strength is user experience and model coverage.

**Use it** for a smooth local chat and agent experience.
**RAGit differs** by being open source and by treating document retrieval as the core
feature: depth levels, resumable indexing, hybrid search and citations.

### AnythingLLM — [anythingllm.com](https://anythingllm.com)

MIT-licensed, desktop and Docker. Document knowledge is built in, alongside a meeting
assistant, web search, agents and a custom tool builder. 69k+ GitHub stars at the time of
writing.

**Use it** for a team knowledge product with meeting capture and web search.
**RAGit differs** by staying narrower and more inspectable: a small Rust core, a curated
model catalog with hardware fitness, and a retrieval pipeline you can reason about
end to end.

### Open WebUI — [openwebui.com](https://openwebui.com)

A self-hosted web platform that connects to Ollama, OpenAI, Anthropic and compatible
APIs, with RAG tools, Python extensions, SSO, RBAC and audit logs. 161k+ GitHub stars at
the time of writing.

**Use it** when an organisation wants one browser-accessible platform with SSO.
**RAGit differs** by being a native desktop application with an embedded engine — no
server to run, no browser tab, and Team Mode is a LAN convenience rather than a
deployment model.

### Jan — [jan.ai](https://jan.ai)

An open-source desktop chat client for local models with optional online providers;
7.4M+ downloads, with "memory" listed as coming soon.

**Use it** for a simple open-source local chat.
**RAGit differs** by shipping the retrieval stack (index, vectors, citations) rather than
chat alone.

## Where RAGit is deliberately different

- **The engine is verified.** The `llama.cpp` archive is pinned by release and SHA-256;
  an archive without a pinned digest is refused.
- **The catalog names real files.** Every quant points at a single-file GGUF that exists
  in its repo; search results resolve their file name from Hugging Face instead of
  guessing one.
- **Indexing is a first-class job.** Five cumulative depths, pause / resume / cancel, a
  per-file cursor, crash recovery, and chunk de-duplication on re-index.
- **Retrieval is inspectable.** Dense vectors and full-text search fused with RRF, an
  optional lexical pass, and `file#chunk` labels on every citation.
- **Two processes, no stalls.** Chat and embeddings run on separate ports, so indexing
  does not block a conversation.

## Where the others are ahead

- **Ollama**: model breadth and an ecosystem of clients.
- **AnythingLLM**: meeting capture, web search, agents and document chat in one product.
- **Open WebUI**: multi-user polish — SSO, audit logs, enterprise deployment.
- **LM Studio**: UX refinement and MLX performance on Apple hardware.
- **Jan**: the shortest path from install to a local chat.

## Evaluate it yourself

Feature tables do not answer "is retrieval any good on *my* documents?". Do this on the
corpus you care about:

1. Index the same folder at L2 and L4 in two libraries.
2. Ask ten questions whose answers you know, and check whether the cited chunk contains
   the answer.
3. Compare hit quality with the rerank toggle on and off.
4. Record throughput with `npm run bench` and latency as described in
   [BENCHMARKS.md](./BENCHMARKS.md).

If another tool wins on your corpus, use it — and an issue describing the case is a
useful contribution here.
