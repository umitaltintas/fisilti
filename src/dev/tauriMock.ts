// Browser preview of the main window with a fake Tauri backend, for design
// work without building the app: `bun run dev:preview`, then open
// http://localhost:1420/?lang=tr&state=idle|recording|empty|
// interrupted|onboarding
// Never bundled into the app: vite.config.ts only injects it when
// VITE_TAURI_MOCK=1, ahead of main.tsx.
import { emit } from "@tauri-apps/api/event";
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import defaults from "./default-settings.json";

// ?os=linux|windows|macos picks the platform (typeface, key names).
const params = new URLSearchParams(location.search);
const lang = params.get("lang") ?? "tr";
const recording = params.get("state") === "recording";
const onboarding = params.get("state") === "onboarding";
const firstRun = onboarding || params.get("state") === "empty";
const withInterrupted = params.get("state") === "interrupted";

const os = params.get("os") ?? "macos";

const en = lang === "en";
const now = Date.now();
const day = 86_400_000;

const settings = {
  ...defaults,
  app_language: lang,
  selected_model: "large-v3-turbo",
  custom_words: firstRun ? [] : ["Kubernetes", "pull request", "Fısıltı"],
  word_replacements: firstRun
    ? []
    : [{ from: "e-posta adresim", to: "ornek@fisilti.app" }],
};

const model = (
  id: string,
  name: string,
  description: string,
  engine_type: string,
  size_mb: number,
  is_downloaded: boolean,
  extra: Record<string, unknown> = {},
) => ({
  id,
  name,
  description,
  filename: id,
  url: null,
  sha256: null,
  size_mb,
  is_downloaded,
  is_downloading: false,
  partial_size: 0,
  is_directory: false,
  engine_type,
  accuracy_score: 0.85,
  speed_score: 0.7,
  supports_translation: true,
  is_recommended: id === "large-v3-turbo",
  supported_languages: ["en", "tr", "de", "fr", "es"],
  supports_language_selection: true,
  is_custom: false,
  ...extra,
});

const models = [
  model(
    "large-v3-turbo",
    "Whisper Large v3 Turbo",
    "Fast and accurate, 99 languages.",
    "Whisper",
    1600,
    true,
  ),
  model(
    "parakeet-v3",
    "Parakeet V3",
    "Very fast, 25 European languages.",
    "Parakeet",
    480,
    false,
  ),
  model("small", "Whisper Small", "Light and quick.", "Whisper", 487, false),
  model(
    "openrouter-asr-gpt-4o-mini-transcribe",
    "GPT-4o mini Transcribe",
    "Cloud, via OpenRouter.",
    "OpenRouterAsr",
    0,
    true,
  ),
];

// The first run starts without a model; the download is played back.
let onboardingModels = [
  model(
    "tinyasr-tr-az",
    "TinyASR Turkish (Telegram)",
    "Turkish and Azerbaijani.",
    "TinyAsr",
    62,
    false,
    { supported_languages: ["tr", "az"] },
  ),
  model("bitig-large-v1.0", "Bitig Large", "Turkish.", "Whisper", 1080, false, {
    supported_languages: ["tr"],
  }),
  model("turbo", "Whisper Turbo", "Balanced.", "Whisper", 1600, false),
  model("large", "Whisper Large", "Accurate.", "Whisper", 3100, false),
  model("small", "Whisper Small", "Light.", "Whisper", 487, false),
];

const meetings = firstRun
  ? []
  : [
      {
        id: 3,
        started_at: now - 2 * 3600_000,
        ended_at: now - 3600_000 - 18 * 60_000,
        duration_ms: 42 * 60_000,
        title: en ? "Q4 product roadmap" : "Q4 ürün yol haritası",
        has_summary: true,
        transcript_preview: en
          ? "We need pricing settled by the end of October — three tiers on the enterprise side…"
          : "Fiyatlandırmayı ekim sonuna kadar netleştirmemiz lazım, kurumsal tarafta üç seviye…",
        status: "completed",
      },
      {
        id: 2,
        started_at: now - day - 5 * 3600_000,
        ended_at: now - day - 4 * 3600_000,
        duration_ms: 38 * 60_000,
        title: en
          ? "Customer call — pilot scope"
          : "Müşteri görüşmesi — pilot kapsamı",
        has_summary: true,
        transcript_preview: en
          ? "Agreed on the integration timeline and the first two weeks of the pilot."
          : "Entegrasyon takvimi ve pilotun ilk iki haftası üzerinde anlaştık.",
        status: "completed",
      },
      {
        id: 1,
        started_at: now - 3 * day,
        ended_at: now - 3 * day + 25 * 60_000,
        duration_ms: 25 * 60_000,
        title: en ? "1:1 — Maya" : "1:1 — Mehmet",
        has_summary: false,
        transcript_preview: en
          ? "Career goals, Q4 priorities and the holiday plan."
          : "Kariyer hedefleri, Q4 öncelikleri ve izin planı.",
        status: "completed",
      },
    ];

const dictation = (
  id: number,
  minutesAgo: number,
  app_name: string | null,
  heard: string,
  corrected: string | null,
  insert_ms: number | null,
) => ({
  id,
  file_name: `${id}.wav`,
  timestamp: Math.floor((now - minutesAgo * 60_000) / 1000),
  saved: id === 3,
  title: "",
  transcription_text: heard,
  post_processed_text: corrected,
  post_process_prompt: null,
  post_process_requested: corrected !== null,
  app_name,
  audio_ms: heard ? heard.length * 70 : 2400,
  insert_ms,
});

const history = firstRun
  ? []
  : en
    ? [
        dictation(
          4,
          3,
          "VS Code",
          "please open a pool request against the mane branch and run the tests again",
          "Please open a pull request against the main branch and run the tests again.",
          1130,
        ),
        dictation(
          3,
          95,
          "Mail",
          "I'll share the meeting notes with the team by tomorrow morning.",
          null,
          410,
        ),
        dictation(2, 60 * 26, null, "", null, null),
      ]
    : [
        dictation(
          4,
          3,
          "VS Code",
          "bu pul request'i mein branşa merge etmeden önce testleri bir daha çalıştır",
          "Bu pull request'i main branch'e merge etmeden önce testleri bir daha çalıştır.",
          1130,
        ),
        dictation(
          3,
          95,
          "Thunderbird",
          "Toplantı notlarını yarın sabaha kadar ekiple paylaşıyorum.",
          null,
          410,
        ),
        dictation(
          2,
          60 * 26,
          "Konsole",
          "webhook geldiğinde kuyuya bir event atıp worker'ın işlemesini bekliyoruz",
          "Webhook geldiğinde queue'ya bir event atıp worker'ın işlemesini bekliyoruz.",
          980,
        ),
        dictation(1, 60 * 27, null, "", null, null),
      ];

const segments = recording
  ? [
      {
        text: en
          ? "We're thinking three enterprise tiers — just don't make the entry one too cheap."
          : "Kurumsal tarafta üç seviye düşünüyoruz, giriş seviyesi çok ucuz kalmasın.",
        timestamp_ms: 12_000,
        source: "others",
      },
      {
        text: en
          ? "Summaries should stay in Pro — that's where the value is."
          : "Özetler bence Pro'da kalmalı, asıl değer orada.",
        timestamp_ms: 30_000,
        source: "mic",
      },
      {
        text: en
          ? "Makes sense. Then mobile moves out a quarter."
          : "Mantıklı. Mobil tarafı o zaman bir çeyrek kaydırıyoruz.",
        timestamp_ms: 48_000,
        source: "others",
      },
    ]
  : [];

const session = recording
  ? {
      state: "running",
      meeting_id: 4,
      started_at_ms: now - 24 * 60_000,
      saved_meeting_id: null,
    }
  : {
      state: "idle",
      meeting_id: null,
      started_at_ms: null,
      saved_meeting_id: null,
    };

// A finished meeting for the detail view (`get_meeting`): long enough to
// exercise the summary, the chat and an audio-synced transcript.
const detailLines = en
  ? [
      "We need pricing settled by the end of October — three tiers on the enterprise side.",
      "Summaries should stay in Pro — that's where the value is.",
      "Makes sense. Then mobile moves out a quarter.",
      "Who owns the migration guide for existing customers?",
      "I'll take it, a first draft by Friday.",
      "Let's also confirm the pilot scope with the customer before the announcement.",
    ]
  : [
      "Fiyatlandırmayı ekim sonuna kadar netleştirmemiz lazım, kurumsal tarafta üç seviye düşünüyoruz.",
      "Özetler bence Pro'da kalmalı, asıl değer orada.",
      "Mantıklı. Mobil tarafı o zaman bir çeyrek kaydırıyoruz.",
      "Mevcut müşteriler için geçiş kılavuzunu kim üstleniyor?",
      "Ben alırım, cumaya kadar ilk taslağı çıkarırım.",
      "Duyurudan önce pilot kapsamını müşteriyle de teyit edelim.",
    ];
const detailSegments = Array.from({ length: 24 }, (_, i) => ({
  text: detailLines[i % detailLines.length],
  timestamp_ms: i * 97_000 + 12_000,
  source: i % 2 === 0 ? "others" : "mic",
  speaker: i % 3 === 0 ? (en ? "Speaker 1" : "Konuşmacı 1") : null,
  translation: null,
}));
const detailSummary = en
  ? "## Decisions\n- Three enterprise tiers; pricing settled by **end of October**.\n- Summaries stay in Pro.\n- Mobile moves out one quarter.\n\n## Action items\n- [ ] Migration guide draft — Friday\n- [ ] Confirm pilot scope with the customer\n\n| Topic | Owner |\n| --- | --- |\n| Pricing | Maya |\n| Migration guide | Alex |"
  : "## Kararlar\n- Kurumsal tarafta üç seviye; fiyatlandırma **ekim sonuna** kadar netleşecek.\n- Özetler Pro'da kalıyor.\n- Mobil bir çeyrek kayıyor.\n\n## Yapılacaklar\n- [ ] Geçiş kılavuzu taslağı — cuma\n- [ ] Pilot kapsamını müşteriyle teyit et\n\n| Konu | Sorumlu |\n| --- | --- |\n| Fiyatlandırma | Ayşe |\n| Geçiş kılavuzu | Mehmet |";

const meetingRecord = (id: number) => {
  const row = meetings.find((m) => m.id === id);
  if (!row) throw `Meeting ${id} not found`;
  // Meeting 1 is the bare case: no summary, no audio, no segments.
  const bare = id === 1;
  return {
    ...row,
    transcript: bare
      ? row.transcript_preview
      : detailSegments.map((s) => s.text).join("\n"),
    segments: bare ? [] : detailSegments,
    summary: bare ? null : detailSummary,
    created_at: row.started_at,
    audio_path: bare ? null : "/tmp/meeting.mp3",
    notes: bare
      ? null
      : en
        ? "Follow up on pricing."
        : "Fiyatlandırmayı takip et.",
    usage: null,
  };
};

const handlers: Record<string, (args: Record<string, unknown>) => unknown> = {
  get_app_settings: () => settings,
  get_default_settings: () => defaults,
  get_available_models: () => (onboarding ? onboardingModels : models),
  download_model: async ({ modelId }) => {
    const total = 62e6;
    for (let step = 1; step <= 10; step++) {
      await new Promise((resolve) => setTimeout(resolve, 200));
      await emit("model-download-progress", {
        model_id: modelId,
        downloaded: (total * step) / 10,
        total,
        percentage: step * 10,
      });
    }
    onboardingModels = onboardingModels.map((m) =>
      m.id === modelId ? { ...m, is_downloaded: true } : m,
    );
    await emit("model-download-complete", modelId);
    return null;
  },
  get_current_model: () => settings.selected_model,
  has_any_models_available: () => !onboarding,
  has_any_models_or_downloads: () => true,
  get_transcription_model_status: () => settings.selected_model,
  get_mascot_status: () => ({
    dictation: "idle",
    meeting: "idle",
    meeting_supported: true,
  }),
  set_mascot_menu_open: () => ({ menu_above: true, mascot_left: 72 }),
  get_model_load_status: () => ({
    is_loaded: true,
    current_model: settings.selected_model,
  }),
  get_available_microphones: () => [
    { index: "0", name: "Default", is_default: true },
    { index: "1", name: "MacBook Pro Mikrofonu", is_default: false },
  ],
  get_available_output_devices: () => [
    { index: "0", name: "Default", is_default: true },
  ],
  get_selected_microphone: () => "Default",
  get_selected_output_device: () => "Default",
  check_custom_sounds: () => ({ start: false, stop: false }),
  is_recording: () => false,
  is_laptop: () => true,
  get_clamshell_microphone: () => "Default",
  list_meetings: ({ query }) =>
    meetings.filter((m) =>
      `${m.title} ${m.transcript_preview}`
        .toLocaleLowerCase("tr")
        .includes(((query as string) ?? "").toLocaleLowerCase("tr")),
    ),
  list_interrupted_meetings: () =>
    withInterrupted
      ? [
          {
            id: 9,
            started_at: now - 5 * 3600_000,
            title: en ? "Weekly sync" : "Haftalık senkronizasyon toplantısı",
            has_buffers: true,
          },
        ]
      : [],
  get_meeting: ({ id }) => meetingRecord(id as number),
  get_meeting_audio_path: () => "/tmp/meeting.mp3",
  // Stateful so the AI tab can switch providers / models in the preview.
  set_post_process_provider: ({ providerId }) => {
    settings.post_process_provider_id = providerId as string;
    return null;
  },
  change_post_process_model_setting: ({ providerId, model }) => {
    settings.post_process_models = {
      ...settings.post_process_models,
      [providerId as string]: model as string,
    };
    return null;
  },
  get_agent_clis: () => [
    { cli: "claude_code", available: true },
    { cli: "codex", available: false },
  ],
  get_agent_cli_models: () => [
    {
      id: "opus",
      name: "Opus 5.5",
      description: "Best for everyday, complex tasks",
    },
    {
      id: "sonnet",
      name: "Sonnet 5.5",
      description: "Efficient for routine tasks",
    },
    {
      id: "haiku",
      name: "Haiku 5.5",
      description: "Fastest for quick answers",
    },
  ],
  update_meeting_notes: () => null,
  update_meeting_title: () => null,
  ask_meeting: () =>
    new Promise((resolve) =>
      setTimeout(
        () =>
          resolve(
            en
              ? "Pricing is due by **end of October**, with three enterprise tiers."
              : "Fiyatlandırma **ekim sonuna** kadar netleşecek; kurumsal tarafta üç seviye var.",
          ),
        900,
      ),
    ),
  get_meeting_session: () => session,
  get_meeting_status: () => session.state,
  get_meeting_started_at: () => session.started_at_ms,
  get_meeting_transcript: () => segments.map((s) => s.text).join("\n"),
  get_history_entries: ({ query }) => ({
    entries: history.filter((entry) =>
      `${entry.transcription_text} ${entry.post_processed_text ?? ""}`
        .toLocaleLowerCase("tr")
        .includes(((query as string) ?? "").toLocaleLowerCase("tr")),
    ),
    has_more: false,
  }),
  get_term_suggestions: () =>
    firstRun
      ? []
      : [
          { term: "webhook", heard: "veb huk", count: 4 },
          { term: "queue", heard: en ? "cue" : "kuyu", count: 2 },
        ],
  dismiss_term_suggestion: () => null,
  insert_dictation_again: () => null,
  get_audio_file_path: ({ fileName }) => `/tmp/${fileName as string}`,
  get_calendar_access_status: () => "authorized",
  get_transcription_location: () => ({ cloud_providers: [] }),
  get_supported_import_extensions: () => ["mp3", "m4a", "wav"],
  get_meeting_import_progress: () => null,
  get_windows_microphone_permission_status: () => ({ supported: false }),
  get_app_dir_path: () => "~/Library/Application Support/Fısıltı",
  get_log_dir_path: () => "~/Library/Logs/Fısıltı",
  "plugin:macos-permissions|check_accessibility_permission": () => true,
  "plugin:macos-permissions|check_microphone_permission": () => true,
  "plugin:app|version": () => "0.1.0",
  "plugin:autostart|is_enabled": () => false,
};

function installTauriMock() {
  // plugin-os reads these synchronously.
  (window as unknown as Record<string, unknown>).__TAURI_OS_PLUGIN_INTERNALS__ =
    {
      platform: os,
      os_type: os,
      family: "unix",
      arch: "aarch64",
      version: "15.0",
      eol: "\n",
      exe_extension: "",
    };
  mockWindows("main");
  mockIPC(
    (cmd, payload) => {
      const handler = handlers[cmd];
      if (handler) return handler((payload ?? {}) as Record<string, unknown>);
      if (!cmd.startsWith("plugin:event") && !cmd.startsWith("change_")) {
        console.debug("[tauri-mock] unhandled", cmd);
      }
      return null;
    },
    { shouldMockEvents: true },
  );
}

installTauriMock();

// A live meeting in the preview gets a real-looking title, as the calendar
// lookup would give it a few seconds in.
if (recording) {
  void import("@tauri-apps/api/event").then(({ emit }) =>
    setTimeout(() => {
      void emit("meeting-title-update", {
        id: 4,
        title: en ? "Q4 product roadmap" : "Q4 ürün yol haritası",
      });
    }, 600),
  );
}
