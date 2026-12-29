// Runs TinyASR (site/engine) off the main thread. The recording stays in this
// worker's memory; nothing but the model download touches the network.
const MODEL =
  "https://huggingface.co/TelegramMessenger/TinyASR/resolve/72d3693c9cebc8e41cdcf687e4d3c7f7dab0c92e/models/";
const FILES = ["tr-az.tzf.gz", "silero_vad.onnx.gz"];
const TOTAL = 31313496 + 1936861;
const RATE = 16000;
/** Samples the live pass gets at a time. */
const STEP = 1600;
/** A slow machine that is this far behind stops showing live words. */
const MAX_LAG = 4 * RATE;

let asr = null;
let pcm = new Float32Array(0);
let length = 0;
let resampler = null;
let live = false;
let heard = 0;
let last = null;

// A module with one relaxed-SIMD instruction: valid only where it exists.
const RELAXED = new Uint8Array([
  0, 97, 115, 109, 1, 0, 0, 0, 1, 5, 1, 96, 0, 1, 123, 3, 2, 1, 0, 10, 15, 1,
  13, 0, 65, 1, 253, 15, 65, 2, 253, 15, 253, 128, 2, 11,
]);

const bytes = () => new Uint8Array(asr.memory.buffer);
const output = () =>
  new TextDecoder().decode(
    bytes().slice(asr.out_ptr(), asr.out_ptr() + asr.out_len()),
  );

/** Copy into the engine's memory for the length of one call. */
function lend(arrays, call) {
  const lent = arrays.map((array) => {
    const view = new Uint8Array(
      array.buffer,
      array.byteOffset,
      array.byteLength,
    );
    const at = asr.alloc(view.length);
    bytes().set(view, at);
    return [at, view.length];
  });
  const result = call(...lent.map(([at]) => at));
  for (const [at, size] of lent) asr.dealloc(at, size);
  return result;
}

async function fetchModel() {
  let cache = null;
  try {
    cache = await caches.open("fisilti-tinyasr-1");
  } catch {
    // Private windows may refuse; the model is then fetched every time.
  }
  let loaded = 0;
  return Promise.all(
    FILES.map(async (name) => {
      const url = MODEL + name;
      const kept = await cache?.match(url);
      let packed;
      if (kept) {
        packed = await kept.blob();
      } else {
        const response = await fetch(url);
        if (!response.ok) throw new Error(`HTTP ${response.status}`);
        const parts = [];
        const reader = response.body.getReader();
        for (;;) {
          const { done, value } = await reader.read();
          if (done) break;
          parts.push(value);
          loaded += value.length;
          postMessage({ type: "progress", part: loaded / TOTAL });
        }
        packed = new Blob(parts);
        await cache?.put(url, new Response(packed)).catch(() => {});
      }
      const raw = packed.stream().pipeThrough(new DecompressionStream("gzip"));
      return new Uint8Array(await new Response(raw).arrayBuffer());
    }),
  );
}

async function load() {
  const build = WebAssembly.validate(RELAXED) ? "relaxed" : "simd";
  const [engine, [recognizer, vad]] = await Promise.all([
    fetch(`tinyasr-${build}.wasm`).then((r) => r.arrayBuffer()),
    fetchModel(),
  ]);
  const { instance } = await WebAssembly.instantiate(engine, {
    env: { now: () => performance.now() / 1000 },
  });
  asr = instance.exports;
  const ok = lend([recognizer, vad], (a, v) =>
    asr.load(a, recognizer.length, v, vad.length),
  );
  if (!ok) throw new Error(output());
  postMessage({ type: "ready" });
}

/** Streaming windowed-sinc resampler to 16 kHz. */
class Resampler {
  constructor(rate) {
    this.step = rate / RATE;
    this.cut = Math.min(1, 1 / this.step) * 0.94;
    this.half = Math.ceil(16 * Math.max(1, this.step));
    this.input = new Float32Array(this.half);
    this.at = this.half;
  }
  push(samples) {
    const input = new Float32Array(this.input.length + samples.length);
    input.set(this.input);
    input.set(samples, this.input.length);
    const out = [];
    let at = this.at;
    for (; at + this.half < input.length; at += this.step) {
      let sum = 0;
      const from = Math.ceil(at - this.half);
      const to = Math.floor(at + this.half);
      for (let k = from; k <= to; k++) {
        const x = k - at;
        const y = Math.PI * x * this.cut;
        const sinc = x === 0 ? 1 : Math.sin(y) / y;
        sum +=
          input[k] * sinc * (0.5 + 0.5 * Math.cos((Math.PI * x) / this.half));
      }
      out.push(sum * this.cut);
    }
    const drop = Math.max(0, Math.floor(at) - this.half);
    this.input = input.slice(drop);
    this.at = at - drop;
    return out;
  }
}

function append(samples) {
  if (length + samples.length > pcm.length) {
    const bigger = new Float32Array((length + samples.length) * 2);
    bigger.set(pcm.subarray(0, length));
    pcm = bigger;
  }
  pcm.set(samples, length);
  length += samples.length;
}

const encode = (terms) => new TextEncoder().encode(terms.join("\n"));

function stopLive() {
  if (live) asr.live_stop();
  live = false;
}

/** One step of the live pass, then back to the message queue, so that letting
 * go of the button never waits for it. */
function listen() {
  if (!live) return;
  if (length - heard > MAX_LAG) return stopLive();
  if (length - heard >= STEP) {
    const samples = pcm.slice(heard, heard + STEP);
    heard += STEP;
    if (lend([samples], (at) => asr.live_push(at, STEP))) {
      postMessage({ type: "live", ...JSON.parse(output()) });
    }
    setTimeout(listen, 0);
  } else {
    setTimeout(listen, 30);
  }
}

function transcribe(terms) {
  const started = performance.now();
  const list = encode(terms);
  const ok = lend([last, list], (at, words) =>
    asr.transcribe(at, last.length, words, list.length),
  );
  if (!ok) throw new Error(output());
  postMessage({
    type: "final",
    text: output(),
    speech: last.length / RATE,
    took: (performance.now() - started) / 1000,
  });
}

const on = {
  load,
  start({ terms, rate }) {
    stopLive();
    length = heard = 0;
    resampler = rate === RATE ? null : new Resampler(rate);
    const list = encode(terms);
    live = lend([list], (at) => asr.live_start(at, list.length)) === 1;
    listen();
  },
  audio({ samples }) {
    append(resampler ? resampler.push(samples) : samples);
  },
  stop({ terms }) {
    stopLive();
    last = pcm.slice(0, length);
    transcribe(terms);
  },
  /** The last recording once more, with other terms. */
  again({ terms }) {
    if (last) transcribe(terms);
  },
};

onmessage = async ({ data }) => {
  try {
    await on[data.type](data);
  } catch (error) {
    postMessage({ type: "error", during: data.type, message: String(error) });
  }
};
