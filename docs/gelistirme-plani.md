# Fısıltı geliştirme planı

29 Aralık 2026. Kod incelemesi, bu bilgisayardaki günlükler, sahte veriyle
çekilmiş ekranlar, küçük deneyler ve rakip araştırmasına dayanır.

**Hedef:** Türkçe konuşup İngilizce terim kullanan biri için en iyi dikte
uygulaması. Tuşu bıraktıktan sonra yerel modelle 0,4 sn, yapay zekâ
düzeltmesiyle 1,2 sn içinde doğru metin; hiçbir durumda kaybolan metin yok.

## Ölçülen durum

| Konu                                    | Bugün                                                          | Dayanak                    |
| --------------------------------------- | -------------------------------------------------------------- | -------------------------- |
| Gemini Live dikte, tuş bırakma → metin  | 7–8 sn                                                         | 29 Aralık günlüğü, 2 dikte |
| TinyASR dikte, tuş bırakma → işlem sonu | 0,55 sn (0,2 sn'si metin yazıldıktan sonraki pano beklemesi)   | Günlük, 1 dikte            |
| İngilizce terim doğruluğu (TinyASR)     | %53                                                            | 96 yapay sesli cümle       |
| Boştayken bellek                        | 5 süreç, toplam 750 MB RSS (ortak sayfalar birden çok sayılır) | `ps`                       |

### Terim deneyi (TinyASR çıktısı üzerinde)

| Yöntem                                    | Terim | Terimli cümlede WER | Normal cümlede WER                |
| ----------------------------------------- | ----- | ------------------- | --------------------------------- |
| Ham (96 cümle)                            | %53   | 24,3                | 9,66                              |
| Bugünkü `apply_custom_words`              | %72   | 19,8                | 10,39 (390 cümlenin 40'ı değişti) |
| Ekleri koruyan fonetik prototip           | %76   | 17,7                | 9,75 (7'si değişti)               |
| Ham (24 cümlelik alt küme)                | %62   | 24,7                | 3,72                              |
| Claude Sonnet, bugünkü istem              | %78   | 20,3                | 4,19                              |
| Claude Sonnet, yeni istem                 | %92   | 7,9                 | 3,72                              |
| Claude Sonnet, yeni istem + terim listesi | %99   | 2,2                 | 4,19                              |

Sonnet cümle başına ortanca 0,9 sn, p90 1,0–1,3 sn. Sınırlar: ses yapay,
cümleler kolay tahmin edilir, terim listesi testteki terimleri içeriyor.
Gerçek sesle oranlar daha düşük çıkar; sıralamanın değişmesi beklenmez ama
önce senin kayıtlarınla doğrulanmalı.

### Bulunan hatalar

1. **Gemini Live diktesi boşa bekliyor.** `dictation_live.rs` `finish()` önce
   2,5 sn `turn_complete` bekliyor, `audioStreamEnd` ise ancak ardından gelen
   `session.stop()` ile gidiyor. Son metin bu yüzden geç kalıyor, kayıt baştan
   yükleniyor.
2. **Özel kelimeler Türkçe ekleri siliyor.** `github'a push ettim` →
   `GitHub push ettim`, `Kubernetes'te` → `Kubernetes`.
3. **Dikte geçmişi düzeltilmiş metni göstermiyor**, kopyala düğmesi de ham
   metni kopyalıyor (`HistorySettings.tsx`).
4. **Dikte metinleri günlük dosyasına yazılıyor** (`transcription.rs`,
   `actions.rs`). Geçmişten silinen metin günlükte kalıyor.
5. Geçmiş varsayılan olarak yalnızca 5 dikte saklıyor.
6. Gösterge, metin yazıldıktan sonra pano geri yüklenene kadar açık kalıyor.
7. Altyazı penceresi kapalıyken de bir web süreci bellekte duruyor.

## Aşama 1 — Hatalar ve hız (0.2.7)

- Gemini Live'da elle bitiş: `automaticActivityDetection.disabled`,
  `activityStart` / `activityEnd`; özel kelimeler `customVocabulary` ile gitsin.
  Hedef: son metin < 0,6 sn. Bir kullanıcı ölçümü ~0,3 sn.
- Yeni kelime düzeltici: eki ayır, ses benzerliğiyle eşle, sık Türkçe
  kelimelere dokunma. Prototip başlangıç noktası.
- Yeni varsayılan düzeltme istemi; terim listesi isteme eklensin. İstemi
  değiştirmiş kullanıcılara dokunulmaz.
- 3, 4, 5, 6 ve 7 numaralı hatalar.
- Her dikte için aşama süreleri (içerik olmadan) kaydedilsin.
- Yayından önce Windows derleme denetimi.

**Bitti sayılır:** Live < 1 sn, ek kaybı 0, günlükte metin yok.

## Aşama 2 — Dikte deneyimi ve arayüz

- **Kayıt göstergesi:** canlı metin, düzeltiliyor (Esc ham metni yapıştırır),
  yazıldı + geri al, hata + metin panoda. Yerel modellerde canlı metin, sesin
  konuşurken parça parça çözülmesiyle; bu ayrıca uzun diktede bekleme
  süresini kısaltır.
- **Dikteler sayfası:** arama, hangi uygulama, ham/düzeltilmiş karşılaştırma,
  yeniden yapıştır, sözlüğe ekle. Ses çubuğu yalnızca istenince.
- **Sözlük sayfası:** terimler, "şunu duyunca bunu yaz" kuralları, hazır
  yazılımcı paketi, kısaltmalar. Düzeltmelerden kelime önerisi, onayla eklenir.
- **Tasarım dili:** uygulamayla gelen tek yazı tipi (Linux'ta şu an sistemin
  yedeği görünüyor), tek mor vurgu (oynatıcı mavi), aralık/hareket ölçeği.
- **Metinler:** "Default", "Auto Detect", "Turkish" çevrilsin; sen/siz karışık,
  tek hitap; "transkripsiyon" yerine her yerde aynı sade sözcükler.
- **İlk açılış:** mikrofon testi, kısayol denemesi, donanıma ve dile göre model.
- Ctrl K komut menüsü, tam klavye kullanımı.

**Durum (29 Aralık 2026):** tamamlandı: gösterge, Dikteler ve Sözlük
sayfaları, yazı tipi, Türkçe metinler, simge, yönlendirmeli ilk açılış,
Ctrl K menüsü, dikteyi yeniden yapıştırma ve düzeltmelerden kelime önerisi.
Kalan tek iş ekranla ilgili değil: uzun diktede konuşurken çözme (canlı metin
şimdilik yalnızca gösterim).

## Aşama 3 — Akıllı dikte

- **Uygulamaya göre biçim:** kod düzenleyici, sohbet, e-posta, terminal.
- **Bağlam (isteğe bağlı, kapalı gelir):** seçili metin ve pencere başlığı;
  açık dosyadaki değişken adları.
- **Sesle düzenleme:** metni seç, "bunu kısalt" de.
- **Yerel düzeltme modeli:** Superwhisper S1-mini (Qwen3-0.6B, Apache-2.0,
  M1 Max'te ortanca 155 ms). Türkçesi bilinmiyor; önce aynı testten geçmeli,
  yetmezse Türkçe-İngilizce veriyle ince ayar.
- **Whisper modellerinde terim ağırlığı:** çözücüde önek ağacı. Yayınlanan
  İngilizce sonuçlarda nadir kelime hatası %40–60 azalıyor; aşırı ağırlık
  uydurma metin riskini artırıyor.

## Aşama 4 — Toplantılar

- Özet maddesinden konuşmanın o anına git, sesi oradan çal.
- Bütün toplantılarda soru sor.
- Toplantı öncesi kısa hatırlatma: kimle, geçen sefer ne konuşuldu.
- Claude Code ve benzerleri için yerel MCP sunucusu.
- Konuşmacıya ad ver, sonraki toplantıda tanı.

## Aşama 5 — Kalite güvencesi (Aşama 1'den itibaren sürer)

- Türkçe + terim testi depoya girsin; doğruluk düşerse uyarsın.
- Sayfaların açık/koyu ekran görüntüsü testleri. Bugünkü arayüz testi yalnızca
  sayfanın açıldığına bakıyor.
- 16 dilde eksik 17'şer çeviri.

## Yapılmayacaklar

- Handy'nin son hâlini toptan almak: Handy 0.10 ONNX desteğini kaldırdı,
  mihu bu motorla çalışıyor. Tek tek düzeltmeler alınabilir.
- Yazarken metni doğrudan imlece akıtmak: düzeltme metni değiştirince
  yazılanı silmek gerekir. Canlı metin göstergede kalır.
- Yeni model yarışı: asıl kazanç artık düzeltme katmanında.

## Kaynaklar

- Gemini canlı transkripsiyon: https://aistudio.google.com/docs/live-api/live-transcribe
- `activityEnd` süresi (kullanıcı ölçümü): https://discuss.ai.google.dev/t/gemini-3-5-transcribe-live-websocket-1008-after-activityend/197543
- Wispr Flow süre hedefi (700 ms): https://wisprflow.ai/post/technical-challenges
- Wispr Flow kod düzenleyici desteği: https://docs.wisprflow.ai/articles/6434410694-use-flow-with-cursor-vs-code-and-other-ides
- Superwhisper sürüm notları: https://superwhisper.com/changelog
- Handy 0.10: https://github.com/cjpais/Handy/releases/tag/v0.10.0
- Granola yenilikleri: https://www.granola.ai/updates
- S1-mini ölçümü: https://github.com/pchalasani/claude-code-tools/pull/223
- Whisper terim ağırlığı: https://github.com/hannan72/whisper-ctc-trie-biasing
