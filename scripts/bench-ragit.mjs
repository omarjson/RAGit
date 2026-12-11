#!/usr/bin/env node
// Measure a running RAGit engine and print a Markdown table row.
//
// Usage:
//   node scripts/bench-ragit.mjs --chat-port 11435 --embed-port 11436
//   node scripts/bench-ragit.mjs --chat-port 11435 --runs 5 --tokens 256
//
// The chat server is the llama-server the app launches for the chat model; the
// embed port is the dedicated embedding server. Both listen on 127.0.0.1.
// Throughput comes from llama.cpp's own `timings`, so it matches what the UI shows.

const args = new Map();
for (let i = 2; i < process.argv.length; i += 2) {
  const key = process.argv[i].replace(/^--/, "");
  const value = process.argv[i + 1];
  if (!key || value === undefined) {
    console.error(`Missing value for --${key}`);
    process.exit(2);
  }
  args.set(key, value);
}

const chatPort = Number(args.get("chat-port") ?? 11435);
const embedPort = args.get("embed-port") ? Number(args.get("embed-port")) : null;
const runs = Number(args.get("runs") ?? 3);
const maxTokens = Number(args.get("tokens") ?? 128);

const chatBase = `http://127.0.0.1:${chatPort}`;
const embedBase = embedPort ? `http://127.0.0.1:${embedPort}` : null;

async function getJson(url) {
  const response = await fetch(url);
  if (!response.ok) {
    throw new Error(`${url} -> HTTP ${response.status}`);
  }
  return response.json();
}

async function postJson(url, body) {
  const response = await fetch(url, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
  if (!response.ok) {
    const text = await response.text();
    throw new Error(`${url} -> HTTP ${response.status}: ${text.slice(0, 200)}`);
  }
  return response.json();
}

function completion(body) {
  return postJson(`${chatBase}/v1/chat/completions`, {
    model: "ragit-model",
    stream: false,
    temperature: 0,
    max_tokens: maxTokens,
    messages: body,
  });
}

function mean(values) {
  return values.reduce((sum, value) => sum + value, 0) / values.length;
}

async function main() {
  const props = await getJson(`${chatBase}/props`).catch(() => ({}));
  const model = props.model_path ?? "unknown";
  const build = props.build_info ?? "unknown";
  const context = props.default_generation_settings?.n_ctx ?? "unknown";
  console.log(`# model: ${model}`);
  console.log(`# llama.cpp build: ${build}`);
  console.log(`# context: ${context}`);

  const prompt = [
    {
      role: "user",
      content:
        "Explain in one paragraph why hybrid retrieval combining dense vectors and full-text search works better than either alone.",
    },
  ];

  // Warm-up: the first completion pays for model and prompt cache setup.
  await completion([{ role: "user", content: "Say ok." }]);

  const generation = [];
  const promptSpeed = [];
  for (let run = 0; run < runs; run += 1) {
    const started = Date.now();
    const result = await completion(prompt);
    const elapsed = (Date.now() - started) / 1000;
    const timings = result.timings ?? {};
    generation.push(timings.predicted_per_second ?? 0);
    promptSpeed.push(timings.prompt_per_second ?? 0);
    console.log(
      `# run ${run + 1}: ${timings.predicted_n ?? "?"} tokens in ${elapsed.toFixed(2)} s, ` +
        `${(timings.predicted_per_second ?? 0).toFixed(1)} tok/s`,
    );
  }

  let embedLine = "n/a (no embed server)";
  if (embedBase) {
    const single = Date.now();
    const one = await postJson(`${embedBase}/v1/embeddings`, {
      model: "ragit-model",
      input: ["retrieval augmented generation"],
    });
    const singleMs = Date.now() - single;
    const dims = one?.data?.[0]?.embedding?.length ?? "?";

    const batchTexts = Array.from({ length: 32 }, (_, i) => `passage number ${i + 1}`);
    const batch = Date.now();
    await postJson(`${embedBase}/v1/embeddings`, {
      model: "ragit-model",
      input: batchTexts,
    });
    const batchMs = Date.now() - batch;
    embedLine = `${singleMs} ms / ${batchMs} ms (dim ${dims})`;
  }

  const gpu = process.env.RAGIT_GPU ?? "fill in";
  console.log("");
  console.log("| Date | CPU / GPU | Model (quant) | Context | Gen tok/s | Prompt tok/s | Embed (1 / 32 texts) |");
  console.log("|------|-----------|---------------|--------:|----------:|-------------:|---------------------:|");
  console.log(
    `| ${new Date().toISOString().slice(0, 10)} | ${gpu} | ${model} | ${context} | ` +
      `${mean(generation).toFixed(1)} | ${mean(promptSpeed).toFixed(1)} | ${embedLine} |`,
  );
}

main().catch((error) => {
  console.error(`benchmark failed: ${error.message}`);
  console.error("Is the engine running? Launch a model in Model Hub first.");
  process.exit(1);
});
