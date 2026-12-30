// Draws every screen of the board in a browser with a stubbed Tauri and checks
// that nothing breaks or leaves the window, including long texts and a full room.
//
// Usage: node board.mjs [screenshots folder]
import assert from "node:assert/strict";
import { existsSync, mkdirSync, readFileSync } from "node:fs";
import { createServer } from "node:http";
import { extname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const shots = process.argv[2];
if (shots) mkdirSync(shots, { recursive: true });

const ui = fileURLToPath(new URL("../ui", import.meta.url));
const media = fileURLToPath(new URL("pack", import.meta.url));
const TYPES = {
  ".html": "text/html",
  ".js": "text/javascript",
  ".css": "text/css",
  ".woff2": "font/woff2",
  ".svg": "image/svg+xml",
  ".jpg": "image/jpeg",
  ".mp3": "audio/mpeg",
};
const missing = [];
const server = createServer((request, response) => {
  const path = decodeURIComponent(new URL(request.url, "http://localhost").pathname);
  const file = path.startsWith("/pack/") ? join(media, path.slice(5)) : join(ui, path);
  if (!existsSync(file)) {
    if (path !== "/favicon.ico") missing.push(path);
    return response.writeHead(404).end();
  }
  response.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" });
  response.end(readFileSync(file));
});
await new Promise((resolve) => server.listen(0, resolve));

// Game states

const NAMES = ["Аня", "Борис", "Вера", "Григорий", "Дарья-Александра", "Евгений", "Жанна", "Захар", "Ирина", "Константин Петрович"];
const SCORES = [1200, 1500, -300, 800, 12400, 0, 700, -1500, 2100, 400];
const players = (count) =>
  NAMES.slice(0, count).map((name, i) => ({ id: i + 1, name, score: SCORES[i], active: true, locked_ms: 0 }));
const THEMES = ["Космос", "Русская классика", "Химия", "География", "Музыка", "Начинается на «К»"];
const themes = (names, prices, played) =>
  names.map((name, t) => ({ name, comment: null, cells: prices.map((price, i) => ({ price, played: played(t, i) })) }));
const board = themes(THEMES, [100, 200, 300, 400, 500], (t, i) => t * 5 + i < 7);
const LONG_THEME = "Очень длинное название темы, которое автор пака не стал сокращать: города, реки и озёра";

const question = (text, extra = {}) => ({ theme: "Русская классика", price: 300, kind: "normal", text, media: {}, ...extra });
const PLAIN = question("В этом городе Раскольников совершил своё преступление.");
const LONG = question("Этот учёный предсказал существование нескольких ещё не открытых элементов. ".repeat(9).trim(), { theme: LONG_THEME });

const game = (phase, extra = {}) => ({
  title: "Пак",
  players: players(3),
  round: { index: 0, name: "Первый раунд", kind: "normal" },
  board,
  chooser: 2,
  phase,
  timer: { remaining_ms: 6200, total_ms: 10000 },
  round_timer: null,
  paused: false,
  media_playing: false,
  ...extra,
});
const FINAL = { round: { index: 3, name: "Финал", kind: "final" }, board: [] };
const attempts = [
  { player: 1, correct: false, stake: 300, delta: -300, given: null },
  { player: 2, correct: true, stake: 300, delta: 300, given: null },
];
const choosing = { type: "choosing", player: 2 };
const answering = { type: "answering", player: 2, given: null, attempted: [1], queue: [] };
const reveal = { type: "reveal", answer_media: {}, comment: null, attempts };

const lobby = (count, extra = {}) => ({
  game: null,
  players: players(count).map(({ id, name }) => ({ id, name, connected: id !== 2 })),
  pack_title: "Большой пак к Новому году",
  round_count: 3,
  host_connected: count > 0,
  join_url: "http://192.168.100.123:8080/r/X7VQ",
  join_qr_svg: QR,
  ...extra,
});
const QR = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 29 29"><path fill="#fff" d="M0 0h29v29H0z"/>${Array.from(
  { length: 441 },
  (_, i) => ((i * 7919 + (i >> 3)) % 5 < 2 ? `<path d="M${4 + (i % 21)} ${4 + Math.floor(i / 21)}h1v1h-1z"/>` : ""),
).join("")}</svg>`;

const SCREENS = {
  "lobby-empty": lobby(0, { pack_title: null }),
  lobby: lobby(3),
  "lobby-full": lobby(10, { host_connected: false, pack_title: LONG_THEME }),
  "round-intro": game({ type: "round_intro" }),
  "round-intro-long": game({ type: "round_intro" }, { board: themes(Array(9).fill(LONG_THEME), [100], () => false) }),
  board: game(choosing),
  "board-second-round": game(choosing, { round: { index: 1, name: "Второй раунд", kind: "normal" }, board: themes(THEMES, [200, 400, 600, 800, 1000], (t, i) => (t + i) % 4 === 0) }),
  "board-third-round": game(choosing, { round: { index: 2, name: "Третий раунд", kind: "normal" }, board: themes(THEMES, [300, 600, 900, 1200, 1500], (t, i) => (t * i) % 3 === 1) }),
  "board-large": game(choosing, { players: players(10), board: themes(Array(9).fill(LONG_THEME), [100, 200, 300, 400, 500, 600, 700, 10000], () => false) }),
  "cat-recipient": game({ type: "cat_recipient", from: 2, theme: "Столицы мира", candidates: [1, 3] }),
  "cat-price": game({ type: "cat_price", player: 1, theme: "Столицы мира", options: [100, 500] }),
  "auction-start": game({ type: "auction", theme: "Химия", turn: 2, leader: null, high_bid: 0, all_in: false, out: [] }),
  auction: game({ type: "auction", theme: "Химия", turn: 1, leader: 2, high_bid: 1500, all_in: true, out: [3] }),
  reading: game({ type: "reading", question: PLAIN }),
  buzzing: game({ type: "buzzing", question: PLAIN, attempted: [] }, { players: players(3).map((p) => ({ ...p, locked_ms: p.id === 3 ? 900 : 0 })) }),
  answering: game({ ...answering, question: PLAIN }),
  reveal: game({ ...reveal, question: PLAIN, answer: "Санкт-Петербург" }),
  "reveal-nobody": game({ ...reveal, question: PLAIN, answer: "Санкт-Петербург", attempts: [], comment: "Действие романа «Преступление и наказание» происходит летом 1865 года." }),
  "reveal-long": game({ ...reveal, question: LONG, answer: "Дмитрий Иванович Менделеев, он же автор учебника «Основы химии» и работы о метрологии", comment: "Галлий, скандий и германий открыли при его жизни. ".repeat(4) }, { players: players(10) }),
  image: game({ type: "reading", question: question("Вопрос с картинкой.", { media: { image: "media/sunset.jpg" } }) }),
  "image-long": game({ type: "reading", question: { ...LONG, media: { image: "media/sunset.jpg" } } }),
  sound: game({ type: "buzzing", question: question("Вопрос со звуком.", { media: { audio: "media/звук 1.mp3" } }), attempted: [] }, { media_playing: true, timer: null }),
  "final-themes": game({ type: "final_themes", player: 1, themes: [...THEMES, LONG_THEME].map((name, i) => ({ name, removed: i % 3 === 1 })) }, FINAL),
  "final-bets": game({ type: "final_bets", theme: "Великие реки", waiting: [1, 3] }, FINAL),
  "final-answers": game({ type: "final_answers", question: { ...PLAIN, price: null }, waiting: [1] }, FINAL),
  "final-judging": game({ type: "final_judging", question: { ...PLAIN, price: null }, player: 3, given: "Санкт-Петербург" }, FINAL),
  results: game({ type: "game_over", winners: [2] }, FINAL),
  "results-full": game({ type: "game_over", winners: [5, 10] }, { ...FINAL, players: players(10) }),
  paused: game({ type: "reading", question: PLAIN }, { paused: true }),
};

/** What the window receives: the room with a game in it. */
const sessionState = (state) => (state.phase ? { ...lobby(state.players.length), players: state.players.map((p) => ({ ...p, connected: p.id !== 3 })), game: state } : state);

/** Everything that people read and that sticks out of the window or of its own box. */
function findOverflow() {
  const problems = [];
  const outside = (r) => r.left < -1 || r.top < -1 || r.right > innerWidth + 1 || r.bottom > innerHeight + 1;
  for (const node of document.querySelectorAll("#stage *, #players *")) {
    const name = `${node.tagName}.${node.className} "${node.textContent.slice(0, 40)}"`;
    if (node.className?.includes?.("delta")) continue;
    if (outside(node.getBoundingClientRect())) problems.push(`outside the window: ${name}`);
  }
  for (const node of document.querySelectorAll(".theme, .question .text, .lobby, .side, .card, .results, .cell")) {
    if (node.scrollHeight > node.clientHeight + 2 || node.scrollWidth > node.clientWidth + 2) {
      problems.push(`does not fit: ${node.tagName}.${node.className} "${node.textContent.slice(0, 40)}"`);
    }
  }
  const stage = document.getElementById("stage");
  const last = stage.firstElementChild;
  if (last.getBoundingClientRect().bottom > stage.getBoundingClientRect().bottom + 2) problems.push("the stage covers the players");
  return problems;
}

const browser = await chromium.launch();
const problems = [];

async function openBoard(options) {
  const page = await browser.newPage(options);
  page.on("pageerror", (error) => problems.push(error.message));
  await page.addInitScript((first) => {
    const listeners = {};
    let seq = 1;
    window.show = (state) => listeners.state({ payload: { seq: ++seq, state, pack_dir: "/pack" } });
    window.__TAURI__ = {
      core: {
        invoke: async (command, args) => {
          if (command === "snapshot") return { seq, state: first, pack_dir: "/pack" };
          if (command === "host_entry") return { url: "http://localhost/host", qr_svg: first.join_qr_svg };
          if (command === "media_finished") window.reports = (window.reports ?? 0) + 1;
          if (command === "log" && args.message.startsWith("error")) throw new Error(args.message);
        },
        convertFileSrc: (path) => path,
      },
      event: { listen: async (name, listener) => (listeners[name] = listener) },
    };
  }, lobby(0));
  await page.goto(`http://localhost:${server.address().port}/index.html`);
  await page.waitForFunction(() => document.querySelector(".lobby"));
  await page.evaluate(() => document.fonts.ready);
  return page;
}

const show = (page, state) => page.evaluate((s) => window.show(s), sessionState(state));

// Every screen in a laptop window, on a TV and in the smallest window.
await Promise.all(
  [[1440, 900], [1920, 1080], [960, 600]].map(async ([width, height]) => {
    const save = shots && width === 1440;
    const page = await openBoard({ viewport: { width, height }, deviceScaleFactor: save ? 2 : 1, reducedMotion: "reduce" });
    for (const [name, state] of Object.entries(SCREENS)) {
      await show(page, state);
      await page.waitForFunction(() => [...document.images].every((image) => image.complete));
      await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
      for (const problem of await page.evaluate(findOverflow)) problems.push(`${width}x${height} ${name}: ${problem}`);
      if (save) await page.screenshot({ path: join(shots, `${name}.png`) });
    }
    await show(page, SCREENS["lobby-full"]);
    await page.click("text=Войти как ведущий");
    await page.waitForSelector(".panel .qr");
    for (const problem of await page.evaluate(findOverflow)) problems.push(`${width}x${height} host code: ${problem}`);
    if (save) await page.screenshot({ path: join(shots, "host-code.png") });
    await page.close();
  }),
);

// Motion: a picked panel grows into the question, and scores count up to the real value.
const page = await openBoard({ viewport: { width: 1440, height: 900 } });
await show(page, SCREENS.board);
const picked = structuredClone(board);
picked[3].cells[2].played = true;
await show(page, { ...SCREENS.reading, board: picked });
assert.equal(await page.$eval(".question", (node) => node.getAnimations().length), 1);
await show(page, SCREENS.answering);
assert.equal(await page.$eval(".question", (node) => node.className.includes("enter")), false);
const richer = structuredClone(SCREENS.reveal);
richer.players[1].score += 300;
await show(page, richer);
assert.equal(await page.textContent(".player:nth-child(2) .delta"), "+300");
await page.waitForFunction(() => /^1\s800$/.test(document.querySelector(".player:nth-child(2) .score").textContent), null, { timeout: 5000 });

// The question's timer waits for the clip, and a press pauses it.
const reports = () => page.evaluate(() => window.reports ?? 0);
const clip = game({ type: "buzzing", question: question("Песня.", { media: { audio: "media/звук 1.mp3" } }), attempted: [] }, { media_playing: true, timer: null });
await show(page, clip);
assert.equal(await reports(), 0);
await show(page, game({ ...answering, question: clip.phase.question }));
assert.equal(await page.$eval("audio", (node) => node.paused), true);
await show(page, clip);
await page.$eval("audio", (node) => {
  node.dispatchEvent(new Event("ended"));
});
assert.equal(await reports(), 0);
await page.waitForFunction(() => window.reports === 1, null, { timeout: 20_000 });
await show(page, SCREENS.board);

// A host who is lost during a game can get back in from the board.
const lost = { ...sessionState(SCREENS.board), host_connected: false };
await page.evaluate((state) => window.show(state), lost);
await page.click("#host-lost >> text=Войти как ведущий");
await page.waitForSelector("#host-lost .qr");
await show(page, SCREENS.board);
assert.ok(await page.locator("#host-lost").isHidden());

// A broken file must not stop the game.
const broken = structuredClone(clip);
broken.phase.question.media.audio = "media/none.mp3";
await show(page, broken);
await page.waitForFunction(() => window.reports >= 2, null, { timeout: 5000 });
missing.splice(0, missing.length, ...missing.filter((path) => !path.endsWith("none.mp3")));

assert.deepEqual(problems.filter((message) => !message.includes("none.mp3")), []);
assert.deepEqual(missing, []);
await browser.close();
server.close();
console.log(`The board draws ${Object.keys(SCREENS).length} screens`);
