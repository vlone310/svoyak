// Checks the pack editor in a browser. Tauri is replaced by a stub, while packs
// are parsed and validated by the real core.
//
// Usage: cargo build -p svoyak-core --example pack_json && node editor.mjs
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { createServer } from "node:http";
import { extname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const root = fileURLToPath(new URL("../../../", import.meta.url));
const ui = join(root, "apps/desktop/ui");
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".woff2": "font/woff2" };
const server = createServer((request, response) => {
  const file = join(ui, new URL(request.url, "http://localhost").pathname);
  if (!existsSync(file)) return response.writeHead(404).end();
  response.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" });
  response.end(readFileSync(file));
});
await new Promise((resolve) => server.listen(0, resolve));
const editor = `http://localhost:${server.address().port}/editor.html`;

const core = (input, ...args) =>
  JSON.parse(execFileSync(join(root, "target/debug/examples/pack_json"), args, { input }).toString());
const EMPTY = 'format: 2\ntitle: ""\nrounds: []\n';

let saved = null;
const calls = [];
const backend = {
  load_pack: ({ folder }) => ({
    dir: folder && "/packs/example",
    ...core(folder ? readFileSync(join(root, "packs/example/pack.yaml")) : EMPTY, "yaml"),
  }),
  save_pack: ({ folder, pack }) => {
    const result = core(JSON.stringify(pack));
    saved = result.pack;
    return { folder: folder ?? "new", dir: "/packs/new", problems: result.problems };
  },
  add_media: () => "Кот.png",
  snapshot: () => ({ pack_dir: "/packs/example" }),
  choose_pack: () => null,
};

const browser = await chromium.launch();
const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
await context.exposeFunction("backend", (command, args) => {
  calls.push(command);
  return backend[command]?.(args) ?? null;
});
await context.addInitScript(() => {
  window.__TAURI__ = {
    core: {
      invoke: (command, args) => window.backend(command, args instanceof ArrayBuffer ? {} : args),
      convertFileSrc: (path) => path,
    },
    event: { listen() {} },
  };
});
const page = await context.newPage();
page.setDefaultTimeout(5000);
const errors = [];
page.on("pageerror", (error) => {
  // The board page needs a real backend, only the editor is checked here.
  if (page.url().includes("editor.html")) errors.push(error.message);
});

const settle = () => page.waitForFunction(() => document.getElementById("status").textContent === "Сохранено");
const section = (name) => page.click(`#sections >> text=${name}`);
const question = (round, theme, index) => saved.rounds[round].themes[theme].questions[index];

// An existing pack: question fields and problems.
await page.goto(`${editor}?pack=example`);
await section("Первый раунд");
await page.click(".cell >> nth=7");
assert.equal(await page.locator("#panel >> text=Тема кота").count(), 1);
await page.click("#panel >> text=Аукцион");
await settle();
assert.equal(question(0, 2, 1).type, "auction");
assert.equal(question(0, 2, 1).cat_theme, undefined);

const answer = page.locator('#panel label:has-text("Правильный ответ") input');
await answer.fill("");
await settle();
assert.equal(await page.locator(".cell.bad").count(), 1);
assert.equal(await page.textContent("#problems"), "Осталось доделать: 1");
assert.match(await page.textContent("#panel .issues"), /Нет ответа/);
await answer.fill("Ртуть");
await settle();
assert.ok(await page.locator("#problems").isDisabled());

await page.setInputFiles("#panel input[type=file] >> nth=0", {
  name: "cat.png",
  mimeType: "image/png",
  buffer: Buffer.from("x"),
});
await page.waitForSelector("#panel .preview");
await settle();
assert.equal(question(0, 2, 1).media.image, "Кот.png");

// A question may have its own time.
const time = page.locator('#panel label:has-text("Время на этот вопрос") input');
await time.fill("45");
await settle();
assert.equal(question(0, 2, 1).time, 45);
await time.fill("");
await settle();
assert.equal(question(0, 2, 1).time, undefined);

// Deleting can be undone.
await page.click("text=Удалить вопрос");
await settle();
assert.equal(saved.rounds[0].themes[2].questions.length, 2);
await page.click("text=Вернуть");
await settle();
assert.equal(saved.rounds[0].themes[2].questions.length, 3);

// Prices, columns and theme order.
await page.locator(".price").first().fill("150");
await settle();
assert.equal(saved.rounds[0].prices[0], 150);
await page.hover(".theme >> nth=0");
await page.click(".theme >> nth=0 >> [aria-label=Ниже]");
await settle();
assert.equal(saved.rounds[0].themes[1].name, "Космос");
await page.click("text=Добавить цену");
await settle();
assert.equal(saved.rounds[0].prices.length, 4);
assert.equal(saved.rounds[0].themes[0].questions.length, 4);

// Final and timers.
await section("Финал");
await page.click("text=Удалить финал");
await settle();
assert.equal(saved.final, undefined);
await page.click("text=Добавить финал");
await settle();
assert.equal(saved.final.themes.length, 7);
await section("Пак и правила");
await page.locator(".timers input").nth(0).fill("");
await page.locator(".timers input").nth(1).fill("7.5");
await settle();
assert.equal(saved.rules.timers.choose, null);
assert.equal(saved.rules.timers.reading, 7.5);
assert.equal(saved.rules.false_starts, false);
await page.click("text=Фальстарт");
await settle();
assert.equal(saved.rules.false_starts, true);

// A new pack is stored on the first edit, and "Done" saves the last one.
calls.length = 0;
await page.goto(editor);
await page.waitForSelector(".form");
assert.ok(!calls.includes("save_pack"));
await page.fill("#main input >> nth=0", "Мой пак");
await settle();
assert.equal(saved.title, "Мой пак");
assert.match(page.url(), /pack=new/);
await page.click("#problems");
await page.click("#problems");
assert.equal(await page.evaluate(() => document.activeElement.placeholder), "Тема 2");
await page.click(".cell >> nth=0");
await page.fill("#panel textarea >> nth=0", "Вопрос");
await page.keyboard.press("Escape");
assert.ok(await page.locator("#panel").isHidden());
await page.click("#done");
await page.waitForURL("**/index.html");
assert.equal(question(0, 0, 0).text, "Вопрос");

assert.deepEqual(errors, []);
await browser.close();
server.close();
console.log("The pack editor works");
