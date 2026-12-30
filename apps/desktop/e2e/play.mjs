// Plays a whole game on the running app: a host and three players join from
// phone-sized browsers over the real room server and play every question.
//
// Usage: node play.mjs <app log> <screenshots folder>
// The app prints both links to its standard output, which goes to the log.
// SCREENSHOT is a shell command that saves a picture of the board to $FILE.
import { execSync } from "node:child_process";
import { mkdirSync, readFileSync } from "node:fs";
import { setTimeout as sleep } from "node:timers/promises";
import { devices, webkit, chromium } from "playwright";

const [log, shots] = process.argv.slice(2);
const NAMES = ["Аня", "Борис", "Вера"];
const DEADLINE = Date.now() + 8 * 60_000;
mkdirSync(shots, { recursive: true });

async function link(label) {
  for (let i = 0; i < 100; i++) {
    const found = readFileSync(log, "utf8").match(new RegExp(`${label}: (\\S+)`));
    // The runner has no Wi-Fi, and the server listens on every address.
    if (found) return found[1].replace(/\/\/[^:/]+/, "//127.0.0.1");
    await sleep(200);
  }
  throw new Error(`no "${label}" link in ${log}`);
}

const browser = await (process.env.BROWSER === "chromium" ? chromium : webkit).launch();
const errors = [];

async function open(name, url) {
  const context = await browser.newContext(devices["iPhone 13"]);
  const page = await context.newPage();
  page.on("pageerror", (error) => errors.push(`${name}: ${error.message}`));
  await page.goto(url);
  return page;
}

const taken = new Set();
let pictures = 0;
/** Saves the board once per name. */
function shoot(name) {
  if (taken.has(name) || !process.env.SCREENSHOT) return;
  taken.add(name);
  pictures++;
  execSync(process.env.SCREENSHOT, {
    env: { ...process.env, FILE: `${shots}/${String(pictures).padStart(2, "0")}-${name}.png` },
  });
}

/** Saves a phone's screen once per name. */
async function snap(page, name) {
  if (taken.has(name)) return;
  taken.add(name);
  // Entrance animations are short.
  await sleep(300);
  await page.screenshot({ path: `${shots}/phone-${name}.png` });
}

const labels = (page, selector) =>
  page.$$eval(selector, (nodes) => nodes.filter((n) => n.offsetParent).map((n) => n.textContent));

const joinUrl = await link("Игроки");
const host = await open("host", await link("Ведущий"));
const phones = {};
for (const name of NAMES) {
  const page = await open(name, joinUrl);
  await snap(page, "join");
  await page.fill("#name", name);
  await page.press("#name", "Enter");
  await page.waitForSelector("#game:not([hidden])");
  phones[name] = page;
}
await sleep(500);
shoot("lobby");

/** One move of any player who has something to do besides the buzzer. */
async function playerMove() {
  for (const page of Object.values(phones)) {
    const actions = await labels(page, "#panel:not([hidden]) .actions .action");
    if (actions.length) {
      await snap(page, actions.includes("Пас") ? "auction" : actions.length > 3 ? "choose" : "move");
      const pick = Math.max(actions.indexOf("Пас"), 0);
      if (actions.includes("Пас")) shoot("auction");
      await page.locator("#panel .actions .action").nth(pick).click();
      return true;
    }
    const field = await page.$("#panel:not([hidden]) form input");
    if (field) {
      await snap(page, (await field.getAttribute("max")) ? "bet" : "answer");
      const max = await field.getAttribute("max");
      await field.fill(max ? String(Math.ceil(max / 3)) : "Ответ");
      await page.click("#panel form button");
      return true;
    }
  }
  return false;
}

let presses = 0;
let questions = 0;
let asked = "";
/** The host presses nothing: the timer starts by itself, after the clip if there is one. */
async function buzz() {
  const open = [];
  for (const page of Object.values(phones)) {
    if ((await page.getAttribute("#buzz", "data-look")) === "open") open.push(page);
  }
  if (!open.length) return false;
  // After a wrong answer the same question opens again.
  const title = await host.innerText("#title");
  if (title !== asked) {
    asked = title;
    questions++;
    if (questions <= 3) {
      // Give media time to load and play.
      await sleep(1000);
      shoot(`question-${questions}`);
      await open[0].waitForFunction(() => document.getElementById("hint").textContent.startsWith("Осталось"), null, {
        timeout: 30_000,
      });
    }
    // Nobody presses the fourth question, and it must close without the host.
    if (questions === 4) {
      shoot("question-4");
      await open[0].waitForFunction(() => document.querySelector("#panel h2")?.textContent === "Ответ на табло", null, {
        timeout: 15_000,
      });
      return true;
    }
  }
  await snap(open[0], "buzzer");
  await open[presses++ % open.length].dispatchEvent("#buzz", "pointerdown");
  return true;
}

async function hostMove() {
  const actions = await labels(host, "#actions .action");
  let wanted = actions.find((a) => /^(Начать|Дальше)/.test(a));
  if (actions.includes("Верно")) {
    await snap(host, "host");
    for (const page of Object.values(phones)) {
      if ((await page.getAttribute("#buzz", "data-look")) === "mine") await snap(page, "mine");
    }
  }
  if (actions.includes("Верно")) wanted = presses % 4 === 3 ? "Неверно" : "Верно";
  if (!wanted) return false;
  if (wanted === "Дальше" && questions <= 3) {
    await sleep(500);
    shoot(`answer-${questions}`);
  }
  await host.locator("#actions .action", { hasText: new RegExp(`^${wanted}$`) }).click();
  return true;
}

while (!(await labels(host, "#actions .action")).includes("Новая партия")) {
  if (Date.now() > DEADLINE) {
    shoot("stuck");
    throw new Error(`game did not finish, host sees: ${await host.innerText("body")}`);
  }
  if (questions === 4 && !taken.has("reloaded")) {
    // A phone that lost the page returns to its seat.
    taken.add("reloaded");
    await phones["Борис"].reload();
    await phones["Борис"].waitForSelector("#game:not([hidden])");
  }
  const moved = (await playerMove()) || (await buzz()) || (await hostMove());
  await sleep(moved ? 90 : 60);
}
// The list of players appears line by line.
await sleep(2500);
shoot("results");
console.log(`${await host.innerText("#title")}; questions with a buzzer: ${questions}`);
console.log((await host.innerText("#players")).replace(/\s*\n\s*/g, " "));
await browser.close();
if (errors.length) throw new Error(errors.join("\n"));
