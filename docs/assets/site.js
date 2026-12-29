// The page: the live demo at the top, and links to the latest release.
import { changedWords } from "./word-diff.js";

const $ = (id) => document.getElementById(id);
const copy = JSON.parse($("copy").textContent);
const locale = document.documentElement.lang;
const fill = (text, values) =>
  text.replace(/\{(\w+)\}/g, (_, key) => values[key]);
const number = (value, digits = 1) =>
  new Intl.NumberFormat(locale, { maximumFractionDigits: digits }).format(
    value,
  );

/* ------------------------------------------------------------- the voice */

// The bar of the "f" trails off as sound: at rest a voice getting quieter,
// while someone speaks their last couple of seconds.
const REST = [0.8, 0.42, 0.66, 0.34, 0.5, 0.26, 0.38, 0.2, 0.28, 0.16];
const bars = $("bars");
const calm = matchMedia("(prefers-reduced-motion: reduce)");
let levels = null;

const rest = (i) => (i < REST.length ? REST[i] : 0.1);
function drawBars() {
  [...bars.children].forEach((bar, i) => {
    const level = levels ? 0.1 + 0.9 * (levels[i] ?? 0) : rest(i);
    bar.style.height = `${(level * 100).toFixed(1)}%`;
  });
}
new ResizeObserver(() => {
  // As in the mark: bars 0.22 of its size apart, 0.46 of it high.
  const wanted = Math.ceil(bars.clientWidth / (bars.clientHeight * 0.478)) + 1;
  while (bars.children.length < wanted)
    bars.append(document.createElement("i"));
  while (bars.children.length > wanted) bars.lastChild.remove();
  drawBars();
}).observe(bars);

let lastBar = 0;
/** The loudest lately, so that a quiet microphone moves the bars too. */
let loudest = 0.01;
function hear(samples) {
  let sum = 0;
  for (const x of samples) sum += x * x;
  const loud = Math.sqrt(sum / samples.length);
  loudest = Math.max(loudest * 0.995, loud, 0.01);
  const level = (loud / loudest) ** 0.7;
  const now = performance.now();
  if (now - lastBar > 90) {
    levels = [level, ...(levels ?? [])].slice(0, 60);
    lastBar = now;
  } else if (levels) {
    levels[0] = Math.max(levels[0], level);
  }
  if (!calm.matches) drawBars();
}
function quiet() {
  levels = null;
  drawBars();
}

/* -------------------------------------------------------------- the demo */

const talk = $("talk");
const talkLabel = $("talk-label");
const sample = $("sample");
const terms = $("terms");
const said = $("said");
const note = $("note");
const MAX_SECONDS = 60;
/** Shorter presses switch recording on or off instead of holding it. */
const TAP_MS = 350;
/** The last word is often still on its way when the button is let go. */
const TAIL_MS = 150;

let worker = null;
/** idle → loading → ready ⇄ recording → working → ready */
let state = "idle";
let ready = null;
let context = null;
let source = null;
let pressedAt = 0;
let latched = false;
let before = null;

const list = () => (terms.checked ? copy.terms : []);

function show(next) {
  state = next;
  document.body.dataset.demo = next;
  talkLabel.textContent = copy.talk[next];
  talk.disabled = next === "loading" || next === "working";
  sample.disabled =
    next === "loading" || next === "working" || next === "recording";
  terms.disabled = next === "recording" || next === "working";
}

function fail(message) {
  release();
  quiet();
  note.textContent = message;
  show(ready ? "ready" : "idle");
}

function write(parts) {
  said.replaceChildren(
    ...parts.map(({ text, kind }) => {
      if (!kind) return text;
      const element = document.createElement(kind === "new" ? "mark" : "span");
      if (kind === "pending") element.className = "pending";
      element.textContent = text;
      return element;
    }),
  );
}

function onMessage({ data }) {
  if (data.type === "progress") {
    const part = Math.min(1, data.part);
    talk.style.setProperty("--part", part);
    talkLabel.textContent = fill(copy.talk.progress, {
      percent: Math.floor(part * 100),
    });
  } else if (data.type === "live" && state !== "ready") {
    write([
      { text: data.settled + (data.settled && data.pending ? " " : "") },
      { text: data.pending, kind: "pending" },
    ]);
  } else if (data.type === "final") {
    const text = data.text.trim();
    if (text === "") {
      said.textContent = "";
      note.textContent = copy.nothing;
    } else {
      write(
        before === null
          ? [{ text }]
          : changedWords(before, text).map((part) => ({
              text: part.text,
              kind: part.changed ? "new" : undefined,
            })),
      );
      note.textContent = fill(copy.facts, {
        speech: number(data.speech),
        took: number(data.took, 2),
      });
    }
    before = null;
    show("ready");
  } else if (data.type === "error" && data.during !== "load") {
    console.error(data.message);
    fail(copy.failed);
  }
}

/** Download and start the engine, once. */
function prepare() {
  ready ??= new Promise((resolve, reject) => {
    if (!("DecompressionStream" in window) || !("AudioWorkletNode" in window)) {
      reject(new Error("unsupported"));
      return;
    }
    show("loading");
    note.textContent = "";
    worker = new Worker(new URL("asr-worker.js", import.meta.url));
    worker.addEventListener("message", onMessage);
    worker.addEventListener("message", function first({ data }) {
      if (data.type === "ready") resolve();
      else if (data.type === "error" && data.during === "load")
        reject(new Error(data.message));
      else return;
      worker.removeEventListener("message", first);
    });
    worker.onerror = () => reject(new Error("worker"));
    worker.postMessage({ type: "load" });
  }).then(
    () => show("ready"),
    (error) => {
      console.error(error);
      worker?.terminate();
      worker = ready = null;
      fail(error.message === "unsupported" ? copy.unsupported : copy.noModel);
      throw error;
    },
  );
  return ready;
}

const TAP = `registerProcessor("tap", class extends AudioWorkletProcessor {
  constructor() { super(); this.kept = []; this.count = 0; }
  process([input]) {
    if (input[0]) {
      this.kept.push(input[0].slice()); this.count += input[0].length;
      if (this.count >= 2048) {
        const all = new Float32Array(this.count); let at = 0;
        for (const part of this.kept) { all.set(part, at); at += part.length; }
        this.port.postMessage(all, [all.buffer]); this.kept = []; this.count = 0;
      }
    }
    return true;
  }
});`;

async function audioContext() {
  if (!context) {
    context = new AudioContext();
    const url = URL.createObjectURL(
      new Blob([TAP], { type: "text/javascript" }),
    );
    await context.audioWorklet.addModule(url);
    URL.revokeObjectURL(url);
  }
  await context.resume();
  return context;
}

/** Send what `node` plays to the engine until `release`. */
function record(audio, node, stop) {
  const tap = new AudioWorkletNode(audio, "tap", {
    numberOfOutputs: 1,
    channelCount: 1,
    channelCountMode: "explicit",
  });
  // Some browsers only run a node that leads to the speakers.
  const silent = new GainNode(audio, { gain: 0 });
  node.connect(tap).connect(silent).connect(audio.destination);
  worker.postMessage({ type: "start", terms: list(), rate: audio.sampleRate });
  tap.port.onmessage = ({ data }) => {
    hear(data);
    worker.postMessage({ type: "audio", samples: data }, [data.buffer]);
  };
  const limit = setTimeout(finish, MAX_SECONDS * 1000);
  source = {
    end() {
      clearTimeout(limit);
      node.disconnect();
      tap.disconnect();
      silent.disconnect();
      stop();
    },
  };
  said.textContent = "";
  note.textContent = "";
  show("recording");
}

function release() {
  source?.end();
  source = null;
}

/** End the recording and write it down for good. */
function finish() {
  if (state !== "recording") return;
  show("working");
  latched = false;
  setTimeout(() => {
    release();
    quiet();
    worker?.postMessage({ type: "stop", terms: list() });
  }, TAIL_MS);
}

async function listen() {
  let stream;
  try {
    stream = await navigator.mediaDevices.getUserMedia({
      audio: {
        channelCount: 1,
        echoCancellation: false,
        noiseSuppression: true,
      },
    });
  } catch (error) {
    fail(error.name === "NotAllowedError" ? copy.denied : copy.noMic);
    return;
  }
  const audio = await audioContext();
  record(
    audio,
    new MediaStreamAudioSourceNode(audio, { mediaStream: stream }),
    () => stream.getTracks().forEach((track) => track.stop()),
  );
  // Let go while the permission question was open.
  if (!pressedAt && !latched) latched = true;
}

function press() {
  if (state === "idle") void prepare().catch(() => {});
  else if (state === "recording" && latched) finish();
  else if (state === "ready" && !pressedAt) {
    pressedAt = performance.now();
    void listen();
  }
}
function letGo() {
  if (!pressedAt) return;
  const held = performance.now() - pressedAt;
  pressedAt = 0;
  if (held < TAP_MS) latched = true;
  else finish();
}

talk.addEventListener("pointerdown", (event) => {
  if (event.button !== 0) return;
  // Touch would otherwise lose the button when the finger drifts.
  talk.setPointerCapture(event.pointerId);
  press();
});
talk.addEventListener("pointerup", letGo);
talk.addEventListener("pointercancel", letGo);
talk.addEventListener("contextmenu", (event) => event.preventDefault());
for (const [type, act] of [
  ["keydown", press],
  ["keyup", letGo],
]) {
  talk.addEventListener(type, (event) => {
    if (event.key !== " " && event.key !== "Enter") return;
    event.preventDefault();
    if (!event.repeat) act();
  });
}

sample.addEventListener("click", async () => {
  try {
    await prepare();
    const audio = await audioContext();
    const response = await fetch(new URL("sample.mp3", import.meta.url));
    const buffer = await audio.decodeAudioData(await response.arrayBuffer());
    const player = new AudioBufferSourceNode(audio, { buffer });
    player.connect(audio.destination);
    record(audio, player, () => {
      player.onended = null;
      player.stop();
    });
    latched = true;
    player.onended = finish;
    player.start();
  } catch (error) {
    if (ready) {
      console.error(error);
      fail(copy.failed);
    }
  }
});

// The same words with and without the dictionary; what it changed is marked.
terms.addEventListener("change", () => {
  if (state !== "ready" || said.textContent === "") return;
  before = said.textContent;
  show("working");
  worker.postMessage({ type: "again", terms: list() });
});

show("idle");

/* ----------------------------------------------------------- the release */

const system = (() => {
  const name = (
    navigator.userAgentData?.platform ?? navigator.platform
  ).toLowerCase();
  const agent = navigator.userAgent.toLowerCase();
  if (agent.includes("android")) return "android";
  if (/iphone|ipad/.test(agent)) return null;
  if (name.includes("mac")) return "mac";
  if (name.includes("win")) return "win";
  return name.includes("linux") ? "linux" : null;
})();
if (system) {
  document.querySelector(`[data-os="${system}"]`)?.classList.add("yours");
}

fetch("https://api.github.com/repos/umitaltintas/fisilti/releases/latest")
  .then((response) => (response.ok ? response.json() : Promise.reject()))
  .then((release) => {
    const asset = (end) => release.assets.find((a) => a.name.endsWith(end));
    for (const [os, end] of [
      ["mac", ".dmg"],
      ["win", "-setup.exe"],
    ]) {
      const found = asset(end);
      const link = document.querySelector(`[data-os="${os}"] a`);
      if (found && link) {
        link.href = found.browser_download_url;
        link.querySelector("small").textContent =
          `${number(found.size / 1e6, 0)} MB`;
      }
    }
    $("version").textContent = fill(copy.version, {
      version: release.tag_name.replace(/^v/, ""),
      date: new Intl.DateTimeFormat(locale, { dateStyle: "long" }).format(
        new Date(release.published_at),
      ),
    });
  })
  .catch(() => {});
