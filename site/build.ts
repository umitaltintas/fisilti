// Writes the site (GitHub Pages, docs/): `bun site/build.ts`.
//
// Everything that is not generated lives in docs/assets: styles, the demo's
// script and worker, and TinyASR itself (scripts/build-site-engine.sh).
import { DEVELOPER_TERMS } from "../src/lib/developerTerms";
import { changedWords } from "../src/lib/wordDiff";

const DOCS = `${import.meta.dir}/../docs`;
const SITE = "https://umitaltintas.github.io/fisilti/";
const REPO = "https://github.com/umitaltintas/fisilti";

/** The Android app has releases of its own (tag android-v<version>). The app
 * reads docs/android.json to learn of a newer one, so publish the release
 * before the site. */
const ANDROID = { version: "0.2.0", megabytes: 64 };
const APK = `${REPO}/releases/download/android-v${ANDROID.version}/Fisilti_${ANDROID.version}_android.apk`;

/** What TinyASR hears by itself, and with the developer terms in the
 * dictionary. Real output of docs/assets/tinyasr-*.wasm. */
const PAIRS = [
  [
    "Bakan servisini Docker continer içinde ayağa kaldırıp loglara bakalım.",
    "Backend servisini Docker container içinde ayağa kaldırıp log'lara bakalım.",
  ],
  [
    "Veri tabanında bu tablo için inde yok, curi çok yavaş çalışıyor.",
    "Veri tabanında bu tablo için index yok, query çok yavaş çalışıyor.",
  ],
  [
    "Dün akşam production'a deploy ettik ama bir memory league çıktı.",
    "Dün akşam production'a deploy ettik ama bir memory leak çıktı.",
  ],
];

/** Word error rate on Turkish test sets, see CLAUDE.md. */
const MODELS: [name: string, size: string, ...wer: number[]][] = [
  ["TinyASR", "33 MB", 5.6, 9.1, 11.3],
  ["mihu 66M", "71 MB", 4.3, 7.6, 10.3],
  ["TurkMedSTT", "1,1 GB", 4.8, 6.7, 7.1],
  ["Bitig Large", "1,1 GB", 6.0, 5.8, 11.1],
  ["Whisper Large v3", "1,1 GB", 7.3, 8.2, 11.5],
];

const tr = {
  lang: "tr",
  path: "",
  other: ["en", "en/", "English"],
  title: "Fısıltı: konuş, yazılsın",
  description:
    "Bilgisayarında her uygulamaya konuşarak yaz, toplantılarını yazıya dök. Konuşma tanıma kendi bilgisayarında çalışır. Bu sayfada, tarayıcında deneyebilirsin.",
  nav: [
    ["#dikte", "Dikte"],
    ["#toplanti", "Toplantılar"],
    ["#android", "Android"],
    ["#modeller", "Modeller"],
    ["#indir", "İndir"],
  ],
  h1: "Konuş, yazılsın.",
  lede: "Bir tuşu basılı tut, konuş, bırak. Söylediklerin imlecin olduğu yere yazılır. Aşağıda uygulamadaki motorun aynısı çalışıyor; ses bu sekmeden çıkmaz.",
  hint: "Şunu söylemeyi dene: Bu pull request'i main branch'e merge etmeden önce testleri bir daha çalıştır.",
  sample: "Örnek kaydı oynat",
  terms: "Yazılımcı terimleri",
  demo: {
    talk: {
      idle: "Modeli indir ve dene (33 MB)",
      loading: "İndiriliyor",
      progress: "%{percent} indirildi",
      ready: "Basılı tut ve konuş",
      recording: "Bitirince bırak",
      working: "Yazılıyor…",
    },
    facts: "{speech} saniyelik konuşma, {took} saniyede yazıldı.",
    nothing:
      "Konuşma duyulmadı. Mikrofonuna biraz daha yakın konuşup yeniden dene.",
    denied:
      "Mikrofon izni verilmedi. İzni tarayıcının adres çubuğundan açabilir ya da örnek kaydı oynatabilirsin.",
    noMic: "Mikrofona ulaşılamadı. Bir mikrofon bağla ya da örnek kaydı oynat.",
    noModel: "Model indirilemedi. Bağlantını kontrol edip yeniden dene.",
    failed: "Bir şey ters gitti ve metin yazılamadı. Yeniden dene.",
    unsupported:
      "Bu tarayıcı denemeyi çalıştıramıyor. Güncel bir Chrome, Edge, Firefox ya da Safari ile aç.",
    version: "Son sürüm {version}, {date}.",
  },
  dictation: {
    title: "Hangi uygulamadaysan oraya yazar",
    text: "Kod düzenleyici, sohbet, e-posta, terminal. Fısıltı pencere açmaz; ekranın altında küçük bir gösterge seni dinlediğini gösterir.",
    alt: "Fısıltı'nın Dikteler sayfası: söylenenler güne göre sıralı, birinde yapay zekânın düzelttiği kelimeler işaretli.",
    points: [
      [
        "Konuşurken görürsün",
        "Türkçe konuşurken kelimeler göstergede belirir, tuşu bırakınca son hâli yazılır.",
      ],
      [
        "Geri alabilirsin",
        "Yanlış yere yazıldıysa göstergedeki Geri al düğmesi metni siler.",
      ],
      [
        "Kaybolmaz",
        "Her dikte aranabilir bir listede durur. Eskisini açıp yeniden yapıştırabilirsin.",
      ],
      [
        "İstersen düzelttirirsin",
        "Yapay zekâ noktalamayı ve dil sürçmelerini toparlayabilir. Kapalı gelir.",
      ],
    ],
  },
  dictionary: {
    title: "İngilizce terimlere gelen Türkçe ekleri bozmaz",
    text: "Terimlerini sözlüğe eklersin. Fısıltı kelimeyi ekinden ayırır, sesine göre doğru terimi bulur, eki yerine koyar.",
    heard: "Sözlük olmadan",
    written: "Sözlükle",
    small:
      "Üçü de TinyASR'nin gerçek çıktısı, sentetik sesle okunan cümlelerden. Yukarıdaki denemede de terimleri açıp kapatarak farkı görebilirsin. Her cümleyi düzeltemez.",
  },
  meetings: {
    title: "Toplantıda not tutmayı ona bırak",
    alt: "Süren bir toplantı: solda notlar, sağda canlı döküm.",
    points: [
      [
        "İki tarafı da duyar",
        "Mikrofonunu ve bilgisayarın sesini ayrı kaydeder, konuşmacıları ayırır. Toplantıya bot katılmaz.",
      ],
      [
        "Canlı yazar",
        "Döküm toplantı sürerken oluşur, bitirince saniyeler içinde hazır olur.",
      ],
      [
        "Özetler ve yanıtlar",
        "Kararları ve yapılacakları çıkarır. Toplantıya soru da sorabilirsin.",
      ],
      [
        "Dosyaların senin",
        "Her toplantı Markdown olarak seçtiğin klasöre yazılabilir. Telefon kaydını da içe aktarabilirsin.",
      ],
    ],
  },
  android: {
    title: "Telefonda klavyenin kendisi",
    text: "Fısıltı'nın Android sürümü bir klavye. Yazarken de konuşurken de aynı klavyeden çıkmazsın.",
    alt: 'Fısıltı klavyesi: "calisiyorum" yazılınca önerilerde "çalışıyorum" çıkıyor.',
    points: [
      [
        "Türkçe harflere basmadan yazarsın",
        "calisiyorum yazarsın, çalışıyorum çıkar. Komşu tuşa basmak da sorun olmaz.",
      ],
      [
        "Dil değiştirmezsin",
        "Türkçe ve İngilizce aynı cümlede geçebilir. commitlediğim, GitHub'a gibi ekli terimleri de tanır.",
      ],
      [
        "Konuşarak da yazarsın",
        "Boşluk tuşunu basılı tutup konuş. Türkçe konuşmanı internet olmadan yazar.",
      ],
    ],
  },
  models: {
    title: "33 MB'lık model, 1,1 GB'lık Whisper'a yakın",
    text: "Türkçe için beş yerel modeli aynı kayıtlarda karşılaştırdık. Sayılar yanlış yazılan kelimelerin yüzdesi, düşük olan iyi. İlk açılışta TinyASR önerilir; daha büyüğünü tek tıkla seçebilirsin.",
    head: ["Model", "Boyut", "Kısa cümle", "Okunan metin", "Yayın"],
    small:
      "Kısa cümle: 150 Common Voice kaydı. Okunan metin: 120 FLEURS kaydı. Yayın: 120 yayın kesiti. Aralık 2026.",
  },
  privacy: {
    title: "Sesin ve yazdıkların cihazında kalır",
    text: "Hesap yok, kullanım verisi toplanmaz. Fısıltı ağa model indirirken, güncelleme denetlerken ve senin açtığın bulut özelliklerinde çıkar. Bulut modelleri kapalı gelir, kendi API anahtarınla çalışır.",
  },
  download: {
    title: "İndir",
    version: "Ücretsiz ve açık kaynak.",
    os: [
      [
        "mac",
        "macOS",
        "Apple Silicon, macOS 14.4 ve üstü. İmzalı ve Apple tarafından onaylı.",
        "İndir",
        `${REPO}/releases/latest`,
      ],
      [
        "win",
        "Windows",
        "Windows 10 ve 11, 64 bit. Kod imzası henüz yok; SmartScreen sorarsa Ek bilgi, sonra Yine de çalıştır.",
        "İndir",
        `${REPO}/releases/latest`,
      ],
      [
        "linux",
        "Linux",
        "Hazır paket yok, kaynaktan derlenir. KDE Plasma ve Wayland'de deneniyor.",
        "Derleme kılavuzu",
        `${REPO}/blob/main/BUILD.md`,
      ],
      [
        "android",
        "Android (beta)",
        "Android 9 ve üstü, 64 bit. Klavye olarak kurulur. Kurulum adımları aşağıda.",
        "İndir",
        APK,
      ],
    ],
    install: {
      title: "Android'e kurmak",
      steps: [
        "APK dosyasını telefonunda indir ve aç. Android sorarsa tarayıcına uygulama yükleme izni ver.",
        "Fısıltı'yı aç, üç adımı sırayla tamamla: mikrofona izin ver, klavyeyi aç, Fısıltı'ya geç.",
        "Android, klavyenin yazdıklarını toplayabileceğini söyler. Bu uyarıyı her yeni klavyede gösterir. Fısıltı yazdıklarını hiçbir yere göndermez.",
        "Yeni sürüm çıkınca uygulama haber verir. İndirdiğin dosya eskisinin üzerine kurulur, ayarların kalır.",
      ],
    },
    build: "Kaynaktan derlemek için Rust ve Bun yeterli:",
  },
  footer: [
    `<a href="${REPO}">GitHub'da kaynak kodu</a>`,
    "MIT lisansı",
    `<a href="https://github.com/cjpais/Handy">Handy</a> üzerine kuruldu`,
    `Deneme: Telegram'ın <a href="https://github.com/dkaraush/tinyasr">TinyASR</a> modeli (Apache 2.0)`,
    `Örnek kayıt: <a href="https://huggingface.co/datasets/google/fleurs">FLEURS</a> (CC BY 4.0)`,
  ],
};

const en: typeof tr = {
  lang: "en",
  path: "en/",
  other: ["tr", "../", "Türkçe"],
  title: "Fısıltı: speak and it is typed",
  description:
    "Dictate into any app and turn meetings into text on macOS, Windows and Linux. Speech recognition runs on your own computer. Try it in your browser on this page.",
  nav: [
    ["#dikte", "Dictation"],
    ["#toplanti", "Meetings"],
    ["#android", "Android"],
    ["#modeller", "Models"],
    ["#indir", "Download"],
  ],
  h1: "Speak. It is typed.",
  lede: "Hold a key, talk, let go. Your words land where the cursor is. Below runs the app's own engine for Turkish; your voice stays in this tab. For English and about a hundred other languages the app uses Whisper.",
  hint: "The demo understands Turkish. No Turkish? Play the sample recording.",
  sample: "Play the sample recording",
  terms: "Developer terms",
  demo: {
    talk: {
      idle: "Download the model and try it (33 MB)",
      loading: "Downloading",
      progress: "{percent}% downloaded",
      ready: "Hold and speak Turkish",
      recording: "Let go when you are done",
      working: "Writing…",
    },
    facts: "{speech} seconds of speech, written in {took} seconds.",
    nothing:
      "No speech was heard. Move closer to the microphone and try again.",
    denied:
      "The microphone is blocked. Allow it from the browser's address bar, or play the sample recording.",
    noMic:
      "Couldn't reach a microphone. Connect one, or play the sample recording.",
    noModel:
      "Couldn't download the model. Check your connection and try again.",
    failed: "Something went wrong and the text couldn't be written. Try again.",
    unsupported:
      "This browser can't run the demo. Open the page in a current Chrome, Edge, Firefox or Safari.",
    version: "Latest version {version}, {date}.",
  },
  dictation: {
    title: "It types into whatever app you are in",
    text: "Code editor, chat, email, terminal. No window opens; a small indicator at the bottom of the screen shows that Fısıltı is listening.",
    alt: "The Dictations page: what was said, sorted by day, with the words the AI corrected marked in one of them.",
    points: [
      [
        "See it as you speak",
        "In Turkish, words appear in the indicator while you talk. The final text goes in when you let go.",
      ],
      ["Take it back", "Wrong window? Undo in the indicator removes the text."],
      [
        "Nothing is lost",
        "Every dictation is kept in a searchable list. Open an old one and insert it again.",
      ],
      [
        "Edited if you like",
        "AI can tidy punctuation and slips of the tongue. It is off until you turn it on.",
      ],
    ],
  },
  dictionary: {
    title: "English terms with Turkish endings come out right",
    text: "Turkish glues endings to words, English ones too. Add your terms to the dictionary: Fısıltı splits off the ending, finds the term by its sound, and puts the ending back.",
    heard: "Without the dictionary",
    written: "With it",
    small:
      "All three are TinyASR's real output, from sentences read by a synthetic voice. Turn the terms on and off in the demo above to see the difference. It doesn't fix every sentence.",
  },
  meetings: {
    title: "Let it take the meeting notes",
    alt: "A running meeting: notes on the left, the live transcript on the right.",
    points: [
      [
        "Hears both sides",
        "It records your microphone and the computer's sound separately and tells speakers apart. No bot joins the call.",
      ],
      [
        "Writes live",
        "The transcript grows during the meeting and is ready seconds after you stop.",
      ],
      [
        "Summarises and answers",
        "It pulls out decisions and action items. You can also ask the meeting a question.",
      ],
      [
        "The files are yours",
        "Each meeting can be saved as Markdown in a folder you choose. Recordings from your phone can be imported.",
      ],
    ],
  },
  android: {
    title: "On your phone it is the keyboard",
    text: "Fısıltı for Android is a keyboard. Typing and speaking happen in the same place.",
    alt: 'The Fısıltı keyboard: typing "calisiyorum" suggests "çalışıyorum".',
    points: [
      [
        "Type Turkish without its letters",
        "Type calisiyorum and get çalışıyorum. Hitting the key next to the right one is fine too.",
      ],
      [
        "No language to switch",
        "Turkish and English can share a sentence, down to English terms with Turkish endings.",
      ],
      [
        "Or say it",
        "Hold the space bar and speak. It writes Turkish speech without the internet.",
      ],
    ],
  },
  models: {
    title: "A 33 MB model close to the 1.1 GB Whisper",
    text: "We compared five local models for Turkish on the same recordings. The numbers are the percentage of words written wrong, so lower is better. TinyASR is suggested on first launch for Turkish; a bigger one is a click away.",
    head: ["Model", "Size", "Short sentences", "Read text", "Broadcast"],
    small:
      "Short sentences: 150 Common Voice clips. Read text: 120 FLEURS clips. Broadcast: 120 clips. December 2026.",
  },
  privacy: {
    title: "What you say and type stays on your device",
    text: "No account, no usage tracking. Fısıltı goes online to download models, to check for updates, and for cloud features you turn on. Cloud models are off by default and use your own API key.",
  },
  download: {
    title: "Download",
    version: "Free and open source.",
    os: [
      [
        "mac",
        "macOS",
        "Apple silicon, macOS 14.4 or later. Signed and notarized by Apple.",
        "Download",
        `${REPO}/releases/latest`,
      ],
      [
        "win",
        "Windows",
        "Windows 10 and 11, 64-bit. Not code-signed yet; if SmartScreen asks, choose More info, then Run anyway.",
        "Download",
        `${REPO}/releases/latest`,
      ],
      [
        "linux",
        "Linux",
        "No package yet, so you build it from source. Tested on KDE Plasma with Wayland.",
        "Build guide",
        `${REPO}/blob/main/BUILD.md`,
      ],
      [
        "android",
        "Android (beta)",
        "Android 9 or later, 64-bit. Installs as a keyboard. The steps are below.",
        "Download",
        APK,
      ],
    ],
    install: {
      title: "Installing on Android",
      steps: [
        "Download the APK on your phone and open it. If Android asks, allow your browser to install apps.",
        "Open Fısıltı and go through its three steps: allow the microphone, turn the keyboard on, switch to Fısıltı.",
        "Android will say that the keyboard may collect what you type. It shows this for every new keyboard. Fısıltı sends nothing you type anywhere.",
        "The app tells you when there is a new version. The file you download installs over the old one and your settings stay.",
      ],
    },
    build: "Rust and Bun are all you need to build it yourself:",
  },
  footer: [
    `<a href="${REPO}">Source on GitHub</a>`,
    "MIT license",
    `Built on <a href="https://github.com/cjpais/Handy">Handy</a>`,
    `Demo: <a href="https://github.com/dkaraush/tinyasr">TinyASR</a> by Telegram (Apache 2.0)`,
    `Sample: <a href="https://huggingface.co/datasets/google/fleurs">FLEURS</a> (CC BY 4.0)`,
  ],
};

const escape = (text: string) =>
  text.replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`);

const marked = (before: string, after: string) =>
  changedWords(before, after)
    .map((p) => (p.changed ? `<mark>${escape(p.text)}</mark>` : escape(p.text)))
    .join("");

function page(t: typeof tr): string {
  const root = t.path === "" ? "" : "../";
  const [otherLang, otherPath, otherName] = t.other;
  const points = (list: string[][]) =>
    `<ul class="points">${list
      .map(
        ([title, text]) =>
          `<li><h3>${escape(title)}</h3><p>${escape(text)}</p></li>`,
      )
      .join("")}</ul>`;
  const shot = (name: string, alt: string) => `<picture>
          <source srcset="${root}screens/${name}-${t.lang}-dark.webp" media="(prefers-color-scheme: dark)" />
          <img class="shot" src="${root}screens/${name}-${t.lang}-light.webp" width="1920" height="1200" loading="lazy" alt="${escape(alt)}" />
        </picture>`;
  const decimal = new Intl.NumberFormat(t.lang, { minimumFractionDigits: 1 });
  const best = [0, 1, 2].map((i) =>
    Math.min(...MODELS.map((m) => m[i + 2] as number)),
  );

  return `<!doctype html>
<!-- Generated by site/build.ts. Edit that file. -->
<html lang="${t.lang}">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <title>${escape(t.title)}</title>
    <meta name="description" content="${escape(t.description)}" />
    <meta property="og:title" content="${escape(t.title)}" />
    <meta property="og:description" content="${escape(t.description)}" />
    <meta property="og:type" content="website" />
    <meta property="og:url" content="${SITE}${t.path}" />
    <meta property="og:image" content="${SITE}screens/card-${t.lang}.png" />
    <meta name="twitter:card" content="summary_large_image" />
    <meta name="theme-color" content="#5b2be0" media="(prefers-color-scheme: light)" />
    <meta name="theme-color" content="#35178f" media="(prefers-color-scheme: dark)" />
    <link rel="canonical" href="${SITE}${t.path}" />
    <link rel="alternate" hreflang="tr" href="${SITE}" />
    <link rel="alternate" hreflang="en" href="${SITE}en/" />
    <link rel="icon" type="image/png" href="${root}icon.png" />
    <link rel="preload" href="${root}assets/inter-latin-wght-normal.woff2" as="font" type="font/woff2" crossorigin />
    <link rel="stylesheet" href="${root}assets/site.css" />
  </head>
  <body data-demo="idle">
    <header class="voice">
      <nav>
        <a class="name" href="#">Fısıltı</a>
        ${t.nav.map(([href, name], i) => `<a href="${href}"${i < 3 ? ' class="inner"' : ""}>${escape(name)}</a>`).join("\n        ")}
        <a href="${REPO}">GitHub</a>
        <a href="${otherPath}" hreflang="${otherLang}" lang="${otherLang}">${otherName}</a>
      </nav>
      <div class="stage">
        <h1>${escape(t.h1)}</h1>
        <p class="lede">${escape(t.lede)}</p>
        <div class="paper"><p><span id="said" lang="tr" role="status"></span><span class="hint">${escape(t.hint)}</span><span class="caret" aria-hidden="true"></span></p></div>
        <div class="controls">
          <button id="talk" type="button"><span id="talk-label">${escape(t.demo.talk.idle)}</span></button>
          <button id="sample" type="button">${escape(t.sample)}</button>
          <label class="switch"><input id="terms" type="checkbox" checked />${escape(t.terms)}</label>
        </div>
        <p id="note" role="status"></p>
      </div>
      <div class="mark" aria-hidden="true">
        <svg viewBox="238 166 430 680"><path d="M600 284C570 238 526 230 492 240C442 254 424 300 424 356V776" stroke-width="104" /><path d="M290 500H424" stroke-width="100" /></svg>
        <div id="bars"></div>
      </div>
    </header>

    <main>
      <section class="band use" id="dikte">
        <h2>${escape(t.dictation.title)}</h2>
        <p>${escape(t.dictation.text)}</p>
        ${shot("dictations", t.dictation.alt)}
        ${points(t.dictation.points)}
      </section>

      <section class="band tint">
        <h2>${escape(t.dictionary.title)}</h2>
        <p>${escape(t.dictionary.text)}</p>
        <ul class="pairs" lang="tr">
          ${PAIRS.map(
            ([heard, written]) =>
              `<li><p><b lang="${t.lang}">${escape(t.dictionary.heard)}</b>${escape(heard)}</p><p><b lang="${t.lang}">${escape(t.dictionary.written)}</b>${marked(heard, written)}</p></li>`,
          ).join("\n          ")}
        </ul>
        <p class="small">${escape(t.dictionary.small)}</p>
      </section>

      <section class="band meet" id="toplanti">
        <div>
          <h2>${escape(t.meetings.title)}</h2>
          ${points(t.meetings.points)}
        </div>
        ${shot("meeting", t.meetings.alt)}
      </section>

      <section class="band phone" id="android">
        <div>
          <h2>${escape(t.android.title)}</h2>
          <p>${escape(t.android.text)}</p>
          ${points(t.android.points)}
        </div>
        <picture>
          <source srcset="${root}screens/keyboard-${t.lang}-dark.webp" media="(prefers-color-scheme: dark)" />
          <img class="shot" src="${root}screens/keyboard-${t.lang}-light.webp" width="1080" height="1028" loading="lazy" alt="${escape(t.android.alt)}" />
        </picture>
      </section>

      <section class="band tint" id="modeller">
        <h2>${escape(t.models.title)}</h2>
        <p>${escape(t.models.text)}</p>
        <div class="scroll">
          <table>
            <thead><tr>${t.models.head.map((h) => `<th scope="col">${escape(h)}</th>`).join("")}</tr></thead>
            <tbody>
              ${MODELS.map(([name, size, ...wer]) => {
                const cells = wer.map((value, i) => {
                  const text = decimal.format(value);
                  return `<td>${value === best[i] ? `<strong>${text}</strong>` : text}</td>`;
                });
                return `<tr><th scope="row">${name}</th><td>${t.lang === "tr" ? size : size.replace(",", ".")}</td>${cells.join("")}</tr>`;
              }).join("\n              ")}
            </tbody>
          </table>
        </div>
        <p class="small">${escape(t.models.small)}</p>
      </section>

      <section class="band private">
        <h2>${escape(t.privacy.title)}</h2>
        <p>${escape(t.privacy.text)}</p>
      </section>

      <section class="band" id="indir">
        <h2>${escape(t.download.title)}</h2>
        <p id="version">${escape(t.download.version)}</p>
        <div class="get">
          ${t.download.os
            .map(
              ([os, name, text, action, href]) =>
                `<section data-os="${os}"><h3>${name}</h3><p>${escape(text)}</p><a class="button" href="${href}">${escape(action)} <small>${os === "android" ? `${ANDROID.version}, ${ANDROID.megabytes} MB` : ""}</small></a></section>`,
            )
            .join("\n          ")}
        </div>
        <div class="install">
          <h3>${escape(t.download.install.title)}</h3>
          <ol>${t.download.install.steps.map((step) => `<li>${escape(step)}</li>`).join("")}</ol>
        </div>
        <p class="build">${escape(t.download.build)}</p>
        <pre>git clone ${REPO}
cd fisilti
bun install
bun run tauri build</pre>
      </section>
    </main>

    <footer>${t.footer.map((item) => `<span>${item}</span>`).join("")}</footer>

    <script id="copy" type="application/json">${JSON.stringify({ ...t.demo, terms: DEVELOPER_TERMS }).replace(/</g, "\\u003c")}</script>
    <script type="module" src="${root}assets/site.js"></script>
  </body>
</html>
`;
}

for (const t of [tr, en])
  await Bun.write(`${DOCS}/${t.path}index.html`, page(t));

await Bun.write(
  `${DOCS}/android.json`,
  JSON.stringify({ version: ANDROID.version, url: APK }) + "\n",
);

// The demo marks changed words the way the app does.
const diff = await Bun.file(`${import.meta.dir}/../src/lib/wordDiff.ts`).text();
await Bun.write(
  `${DOCS}/assets/word-diff.js`,
  "// Generated from src/lib/wordDiff.ts by site/build.ts.\n" +
    new Bun.Transpiler({ loader: "ts" }).transformSync(diff),
);
