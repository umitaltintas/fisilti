// Product screenshots for the site (docs/screens), rendered against the fake
// backend. Start it first: `VITE_TAURI_MOCK=1 bunx vite --port 1430`, then
//   SHOT_BROWSER=<chromium> bun scripts/site-shots.ts
// Needs ImageMagick for the WebP files. The link preview cards come from the
// site itself, so run `bun site/build.ts` before.
import { chromium, type Page } from "@playwright/test";
import { $ } from "bun";

const BASE = "http://localhost:1430";
const OUT = "docs/screens";
const NOTES = {
  tr: "Fiyatlar ekim sonuna kadar netleşecek\n• Kurumsal: üç seviye, giriş çok ucuz olmasın\n• Özetler Pro'da kalıyor",
  en: "Pricing settled by the end of October\n• Enterprise: three tiers, entry not too cheap\n• Summaries stay in Pro",
};

const browser = await chromium.launch({
  executablePath: process.env.SHOT_BROWSER || undefined,
});

for (const lang of ["tr", "en"] as const) {
  for (const colorScheme of ["light", "dark"] as const) {
    const shoot = async (
      name: string,
      state: string,
      act: (page: Page) => Promise<void>,
    ) => {
      const page = await browser.newPage({
        viewport: { width: 960, height: 600 },
        deviceScaleFactor: 2,
        colorScheme,
      });
      await page.goto(`${BASE}/?lang=${lang}&os=linux&state=${state}`);
      await page.waitForTimeout(1200);
      await act(page);
      await page.waitForTimeout(500);
      const png = `${OUT}/${name}.png`;
      await page.screenshot({ path: png });
      await $`magick ${png} -quality 84 ${OUT}/${name}-${lang}-${colorScheme}.webp && rm ${png}`;
      await page.close();
    };
    await shoot("dictations", "idle", (page) =>
      page.locator("main li button").first().click(),
    );
    await shoot("meeting", "recording", async (page) => {
      await page.locator("nav button").nth(2).click();
      await page.waitForTimeout(500);
      const notes = page.locator("textarea").first();
      await notes.fill(NOTES[lang]);
      await notes.blur();
    });
  }
}

// Link previews: the top of the page, set larger.
const site = Bun.serve({
  port: 0,
  fetch: (request) => {
    const path = new URL(request.url).pathname.replace(/\/$/, "/index.html");
    return new Response(Bun.file(`docs${path}`));
  },
});
for (const [lang, path, text] of [
  ["tr", "", "Her uygulamaya konuşarak yaz. Sesin bilgisayarında kalır."],
  ["en", "en/", "Dictate into any app. Your voice stays on your computer."],
]) {
  const page = await browser.newPage({
    viewport: { width: 1200, height: 630 },
    colorScheme: "light",
  });
  await page.goto(`${site.url}${path}`);
  await page.addStyleTag({
    content: `nav a:not(.name), .paper, .controls, #note { display: none !important }
      nav { padding: 40px 60px 0 !important; font-size: 24px } nav .name { font-size: 28px !important }
      .stage { padding: 36px 60px 0 !important } h1 { font-size: 104px !important }
      .lede { font-size: 28px !important; max-width: none !important }
      .mark { --size: 360px !important; margin-top: 30px !important; padding-inline-start: 50px !important }`,
  });
  await page.locator(".lede").evaluate((p, value) => {
    p.textContent = value;
  }, text);
  await page.waitForTimeout(400);
  await page.screenshot({ path: `${OUT}/card-${lang}.png` });
}
await site.stop();
await browser.close();
