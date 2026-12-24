// The window draws the state sent by Rust. The game itself is run from the phones.
import { openPacks } from "./packs.js";
import { playSound } from "./sounds.js";
import { el, log, showError, text } from "./dom.js";

const { invoke, convertFileSrc } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const $ = (id) => document.getElementById(id);
const stage = $("stage");
const playersBar = $("players");

/** Session state from Rust: the lobby and, once started, the core's game state. */
let view = null;
let packDir = null;
let seq = 0;
/** Everything on screen except timers. The screen is rebuilt only when it changes. */
let drawn = "";
/** The host link reveals answers, so it is loaded only when the host asks for it. */
let hostEntry = null;

/** Runs a Rust command and shows its error, if any. */
async function call(command, args) {
  try {
    return await invoke(command, args);
  } catch (error) {
    showError(error);
  }
}

const number = new Intl.NumberFormat("ru-RU");
const score = (value) => number.format(value).replace("-", "−");
const signed = (value) => (value > 0 ? `+${score(value)}` : score(value));
const nameOf = (id) => view.game.players.find((player) => player.id === id)?.name ?? "";
const names = (ids) => ids.map(nameOf).join(", ");
const timerBar = () => el("div", { className: "timer idle" }, el("i"));
const qr = (svg, alt) =>
  el("img", { className: "qr", alt, src: `data:image/svg+xml,${encodeURIComponent(svg)}` });

// Lobby

function lobby() {
  const { players } = view;
  const ready = view.pack_title !== null && view.host_connected && players.length > 0;
  const list = players.map((player) =>
    text("li", player.connected ? "" : "offline", player.name),
  );
  return el(
    "section",
    { className: "lobby" },
    el(
      "div",
      {},
      text("h1", "", "Своя игра"),
      el(
        "div",
        { className: "join" },
        qr(view.join_qr_svg, "QR-код для игроков"),
        text("h2", "", "Игроки, наведите камеру телефона"),
      ),
      text("p", "url", view.join_url),
      new URL(view.join_url).hostname === "127.0.0.1"
        ? text("p", "warning", "Компьютер не подключён к сети. Подключите его к Wi-Fi и перезапустите игру.")
        : text("p", "hint", "Телефоны и компьютер должны быть в одной сети Wi-Fi"),
    ),
    el(
      "div",
      { className: "side" },
      packPanel(),
      hostPanel(),
      el(
        "section",
        { className: "roster" },
        text("h2", "", players.length ? `Игроки: ${players.length}` : "Ждём игроков"),
        el("ul", {}, ...list),
      ),
      el("button", {
        className: "primary",
        disabled: !ready,
        textContent: ready ? "Начать игру" : startBlocker(),
        onclick: () => call("begin"),
      }),
    ),
  );
}

function startBlocker() {
  if (view.pack_title === null) return "Выберите пак";
  return view.host_connected ? "Ждём игроков" : "Ждём ведущего";
}

function packPanel() {
  return el(
    "section",
    { className: "panel" },
    el(
      "div",
      {},
      text("h2", "", view.pack_title ?? "Пак не выбран"),
      text("p", "", view.pack_title === null ? "" : `Раундов: ${view.round_count}`),
    ),
    el("button", {
      className: "quiet",
      textContent: "Выбрать пак",
      onclick: () => openPacks(),
    }),
  );
}

function hostPanel() {
  if (view.host_connected) {
    return el("section", { className: "panel" }, text("h2", "", "Ведущий подключился"));
  }
  if (!hostEntry) {
    return el(
      "section",
      { className: "panel" },
      el(
        "div",
        {},
        text("h2", "", "Ждём ведущего"),
        text("p", "", "По его коду видны ответы, поэтому код скрыт"),
      ),
      el("button", {
        className: "quiet",
        textContent: "Войти как ведущий",
        onclick: async () => {
          hostEntry = (await call("host_entry")) ?? null;
          draw();
        },
      }),
    );
  }
  return el(
    "section",
    { className: "panel" },
    qr(hostEntry.qr_svg, "QR-код для ведущего"),
    el(
      "div",
      {},
      text("h2", "", "Код только для ведущего"),
      text("p", "", "Наведите камеру телефона или ведите с этого компьютера"),
      el("button", {
        className: "quiet",
        textContent: "Открыть здесь",
        onclick: () => call("open_host_page"),
      }),
      el("button", {
        className: "quiet",
        textContent: "Скрыть",
        onclick: () => {
          hostEntry = null;
          draw();
        },
      }),
    ),
  );
}

// Game screens, one per core phase

function card(title, ...children) {
  return el("section", { className: "card" }, text("h1", "", title), ...children, timerBar());
}

function roundIntro() {
  const { round, board } = view.game;
  const themes = board.map((theme) => text("li", "", theme.name));
  return card(round.name, el("ul", { className: "plain themes" }, ...themes));
}

function board() {
  const rows = view.game.board.map((theme) =>
    el(
      "div",
      { className: "row", style: `--cells: ${theme.cells.length}` },
      text("div", "theme", theme.name),
      ...theme.cells.map((cell) =>
        text("div", cell.played ? "cell played" : "cell", cell.played ? "" : score(cell.price)),
      ),
    ),
  );
  return el("section", { className: "board" }, ...rows);
}

function catRecipient(phase) {
  return card(
    "Кот в мешке",
    text("p", "lead", phase.theme),
    text("p", "status", `${nameOf(phase.from)} решает, кому его отдать`),
  );
}

function catPrice(phase) {
  return card(
    "Кот в мешке",
    text("p", "lead", phase.theme),
    text(
      "p",
      "status",
      `${nameOf(phase.player)} выбирает цену: ${phase.options.map(score).join(" или ")}`,
    ),
  );
}

function auction(phase) {
  const leader =
    phase.leader === null
      ? "Ставок ещё нет"
      : `${nameOf(phase.leader)}: ${score(phase.high_bid)}${phase.all_in ? ", ва-банк" : ""}`;
  return card(
    "Аукцион",
    text("p", "lead", phase.theme),
    text("p", "status", leader),
    text("p", "status", `Ставку делает ${nameOf(phase.turn)}`),
  );
}

function question(phase) {
  const { question, answer, comment } = phase;
  const hasAnswerMedia = Object.keys(phase.answer_media ?? {}).length > 0;
  const media = mediaNodes(hasAnswerMedia ? phase.answer_media : question.media, phase.type);
  const opening = !stage.querySelector(".question");
  return el(
    "section",
    { className: `question ${opening ? "" : "steady"}` },
    el(
      "header",
      {},
      text("span", "", question.theme),
      text("b", "", question.price === null ? "" : score(question.price)),
    ),
    el(
      "div",
      { className: `text ${question.text.length > 140 || media.length ? "long" : ""}` },
      question.text ? text("p", "words", question.text) : null,
      ...media,
      answer === undefined ? null : text("span", "answer", answer),
      comment ? text("p", "status", comment) : null,
    ),
    el("div", {}, text("p", "status", questionStatus(phase)), timerBar()),
  );
}

/** Playing elements by source, so that a redraw does not restart them. */
let mediaElements = new Map();

/** Image, audio and video of a question. Sound pauses while somebody is answering. */
function mediaNodes(media, phase) {
  const playing = ["reading", "buzzing", "final_answers", "reveal"].includes(phase) && !view.game.paused;
  const kept = new Map();
  const nodes = [];
  for (const [kind, tag] of [["image", "img"], ["video", "video"], ["audio", "audio"]]) {
    if (!media[kind] || packDir === null) continue;
    const src = convertFileSrc(`${packDir}/${media[kind]}`);
    const node =
      mediaElements.get(src) ??
      el(tag, {
        className: "media",
        src,
        onplaying: () => log(`playing: ${media[kind]}`),
        onerror: () => showError(`Не удалось показать файл «${media[kind]}»`),
      });
    kept.set(src, node);
    nodes.push(node);
    if (kind === "audio") nodes.push(text("p", "sound", "♪"));
    if (kind !== "image") queueMicrotask(() => (playing ? play(node) : node.pause()));
  }
  mediaElements = kept;
  return nodes;
}

function play(node) {
  if (node.ended) return;
  node.play().catch((error) => {
    // A pause right after the start is not a failure.
    if (error.name !== "AbortError") showError("Не удалось включить звук или видео");
  });
}

function questionStatus(phase) {
  switch (phase.type) {
    case "reading":
      return phase.answerer === null ? "Слушаем вопрос" : `Играет ${nameOf(phase.answerer)}`;
    case "buzzing":
      return "Жмите кнопку!";
    case "answering":
      return `Отвечает ${nameOf(phase.player)}`;
    case "reveal":
      return phase.attempts.length === 0
        ? "Никто не ответил"
        : phase.attempts.map((a) => `${nameOf(a.player)}: ${signed(a.delta)}`).join(", ");
    case "final_answers":
      return phase.waiting.length === 0 ? "Все ответили" : `Пишут ответ: ${names(phase.waiting)}`;
    case "final_judging":
      return `${nameOf(phase.player)} отвечает: ${phase.given || "нет ответа"}`;
  }
}

function finalThemes(phase) {
  const themes = phase.themes.map((theme) =>
    text("li", theme.removed ? "removed" : "", theme.name),
  );
  return card(
    view.game.round.name,
    el("ul", { className: "plain themes" }, ...themes),
    text("p", "status", `${nameOf(phase.player)} убирает тему`),
  );
}

function finalBets(phase) {
  return card(
    view.game.round.name,
    text("p", "lead", phase.theme),
    text("p", "status", `Делают ставки: ${names(phase.waiting)}`),
  );
}

function results(phase) {
  const ranked = [...view.game.players].sort((a, b) => b.score - a.score);
  const title = phase.winners.length === 1 ? "Победитель" : "Победители";
  return el(
    "section",
    { className: "results" },
    text("h1", "", `${title}: ${names(phase.winners)}`),
    el(
      "ol",
      {},
      ...ranked.map((player) =>
        el(
          "li",
          { className: phase.winners.includes(player.id) ? "lead" : "" },
          text("span", "", player.name),
          text("span", "", score(player.score)),
        ),
      ),
    ),
    el("button", {
      className: "primary",
      textContent: "Новая игра",
      onclick: () => call("new_game"),
    }),
  );
}

const screens = {
  round_intro: roundIntro,
  choosing: board,
  cat_recipient: catRecipient,
  cat_price: catPrice,
  auction,
  reading: question,
  buzzing: question,
  answering: question,
  reveal: question,
  final_themes: finalThemes,
  final_bets: finalBets,
  final_answers: question,
  final_judging: question,
  game_over: results,
};

// Players bar

/** Style and caption of a player card: [class, caption]. */
function playerStatus(player) {
  const { phase } = view.game;
  const attempt = phase.attempts?.findLast((a) => a.player === player.id);
  if (attempt) return attempt.correct ? ["correct", "Верно"] : ["wrong", "Неверно"];
  if (phase.attempted?.includes(player.id)) return ["wrong", "Неверно"];
  if (["answering", "final_judging"].includes(phase.type) && phase.player === player.id) {
    return ["answering", "Отвечает"];
  }
  if (phase.type === "reading" && phase.answerer === player.id) return ["answering", "Играет"];
  if (player.locked_ms > 0) return ["false_start", "Фальстарт"];
  if (phase.type === "choosing" && phase.player === player.id) return ["", "Выбирает вопрос"];
  if (phase.type === "auction") {
    if (phase.leader === player.id) return ["", `Ставка ${score(phase.high_bid)}`];
    if (phase.out.includes(player.id)) return ["wrong", "Не торгуется"];
  }
  if (!player.active) return ["out", "Не участвует"];
  return ["", ""];
}

function playerCard(player) {
  const [status, caption] = playerStatus(player);
  const online = view.players.find((p) => p.id === player.id)?.connected ?? false;
  return el(
    "div",
    { className: `player ${status} ${online ? "" : "offline"}` },
    text("span", "name", player.name),
    text("span", "note", online ? caption : "Нет связи"),
    text("span", `score ${player.score < 0 ? "minus" : ""}`, score(player.score)),
  );
}

// Updates

function draw() {
  const { game } = view;
  stage.replaceChildren(game ? screens[game.phase.type](game.phase) : lobby());
  playersBar.hidden = !game || game.phase.type === "game_over";
  playersBar.replaceChildren(...(game?.players.map(playerCard) ?? []));
  $("pause").hidden = !game?.paused;
}

function drawTimer() {
  const bar = stage.querySelector(".timer");
  const timer = view.game?.timer;
  if (!bar) return;
  bar.classList.toggle("idle", !timer);
  if (!timer) return;
  bar.classList.toggle("last", timer.remaining_ms <= 3000);
  bar.firstElementChild.style.transform = `scaleX(${timer.remaining_ms / timer.total_ms})`;
}

function update(next) {
  // States may arrive out of order; an older one must not replace a newer one.
  if (next.seq <= seq) return;
  ({ seq, state: view, pack_dir: packDir } = next);
  if (view.host_connected) hostEntry = null;
  const key = JSON.stringify([view, packDir], (name, value) => {
    if (name === "timer" || name === "round_timer") return undefined;
    return name === "locked_ms" ? value > 0 : value;
  });
  if (key !== drawn) {
    drawn = key;
    draw();
  }
  drawTimer();
}

addEventListener("keydown", (event) => {
  if (event.repeat || event.metaKey || event.ctrlKey || event.altKey) return;
  if (event.code === "KeyF") call("toggle_fullscreen");
});

// Subscribe first so that no change is lost between the snapshot and the first event.
await listen("state", ({ payload }) => update(payload));
await listen("game", ({ payload }) => playSound(payload));
update(await invoke("snapshot"));
