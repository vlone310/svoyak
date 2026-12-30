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
/** What is on the stage, to tell a new screen from an update of the same one. */
let scene = "";
/** Scores on screen: they count up to the real ones. */
const shownScores = new Map();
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
/** Colours tell players apart on the board and on their phones; gold, green and red have meanings. */
const COLORS = ["#ff8a5c", "#57c8ff", "#ff86d0", "#b4ec51", "#b9a2ff", "#40e0c8", "#ffb347", "#8fb4ff", "#e8d3b0", "#e58bff"];
const colorOf = (id) => COLORS[id % COLORS.length];
const face = (player) => text("span", "face", [...player.name][0]?.toUpperCase() ?? "");
const timerBar = () =>
  el("div", { className: "clock idle" }, el("div", { className: "timer" }, el("i")), text("b", "", "0"));
const qr = (svg, alt) =>
  el("img", { className: "qr", alt, src: `data:image/svg+xml,${encodeURIComponent(svg)}` });

// Lobby

/** Players already seen in the lobby; only newcomers are animated. */
const seated = new Set();

function lobby() {
  const { players } = view;
  const ready = view.pack_title !== null && view.host_connected && players.length > 0;
  const list = players.map((player) => {
    const fresh = !seated.has(player.id);
    seated.add(player.id);
    return el(
      "li",
      {
        className: `${player.connected ? "" : "offline"} ${fresh ? "new" : ""}`,
        style: `--who: ${colorOf(player.id)}`,
      },
      face(player),
      text("span", "", player.name),
    );
  });
  while (list.length < 4) list.push(el("li", { className: "seat" }));
  return el(
    "section",
    { className: "lobby" },
    el(
      "div",
      {},
      el("h1", { className: "logo", ariaLabel: "Своя игра" }, text("span", "", "Своя "), text("span", "", "игра")),
      el(
        "div",
        { className: "join" },
        qr(view.join_qr_svg, "QR-код для игроков"),
        el(
          "div",
          {},
          text("h2", "", "Игроки, наведите камеру телефона"),
          new URL(view.join_url).hostname === "127.0.0.1"
            ? text("p", "warning", "Компьютер не подключён к сети. Подключите его к Wi-Fi и перезапустите игру.")
            : text("p", "hint", "Телефоны и компьютер должны быть в одной сети Wi-Fi"),
        ),
      ),
      text("p", "url", view.join_url),
      text("p", "hint", "Клавиша F: на весь экран"),
    ),
    el(
      "div",
      { className: `side ${list.length > 6 ? "many" : ""}` },
      packPanel(),
      hostPanel(),
      el(
        "section",
        { className: "roster" },
        text("h2", "", players.length ? `Игроки: ${players.length}` : "Ждём игроков"),
        el("ul", { className: list.length > 6 ? "many" : "" }, ...list),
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
    return el("section", { className: "panel ready" }, text("h2", "", "Ведущий подключился"));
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
      hostCodeButton(),
    );
  }
  return hostCode();
}

const hostCodeButton = () =>
  el("button", {
    className: "quiet",
    textContent: "Войти как ведущий",
    onclick: async () => {
      hostEntry = (await call("host_entry")) ?? null;
      draw();
    },
  });

function hostCode() {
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

/** The host's phone may die in the middle of a game, and only the lobby shows the way in. */
function hostLost() {
  const notice = $("host-lost");
  notice.hidden = !view.game || view.host_connected || view.game.phase.type === "game_over";
  if (notice.hidden) return notice.replaceChildren();
  notice.replaceChildren(text("p", "", "Ведущий не на связи"), hostEntry ? hostCode() : hostCodeButton());
}

// Game screens, one per core phase

function card(title, ...children) {
  const art = title === "Кот в мешке" ? cat() : null;
  return el("section", { className: "card" }, art, text("h1", "", title), ...children, timerBar());
}

function themeList(themes) {
  return el(
    "ul",
    { className: "plain themes", style: `--columns: ${themes.length > 10 ? 3 : 2}` },
    ...themes.map((theme, i) =>
      el("li", { className: theme.removed ? "removed" : "", style: `--i: ${i}` }, theme.name),
    ),
  );
}

/** "Name does something", the name in the player's colour. */
function playerLine(id, before, after = "") {
  return el(
    "p",
    { className: "status", style: `--who: ${colorOf(id)}` },
    before,
    text("b", "", nameOf(id)),
    after,
  );
}

const cat = () => el("img", { className: "cat", alt: "", src: "art/cat.svg" });

function roundIntro() {
  const { round, board } = view.game;
  return card(round.name, themeList(board));
}

function board() {
  const rows = view.game.board.map((theme, row) =>
    el(
      "div",
      {
        className: "row",
        style: `--cells: ${theme.cells.length}`,
      },
      el("div", { className: "theme", style: `--i: ${row * 2}` }, text("span", "", theme.name)),
      ...theme.cells.map((cell, column) =>
        el(
          "div",
          { className: cell.played ? "cell played" : "cell", style: `--i: ${row * 2 + column + 1}` },
          cell.played ? "" : score(cell.price),
        ),
      ),
    ),
  );
  return el("section", { className: "board", style: `--rows: ${rows.length}` }, ...rows, timerBar());
}

function catRecipient(phase) {
  return card(
    "Кот в мешке",
    text("p", "lead", phase.theme),
    playerLine(phase.from, "", " решает, кому его отдать"),
  );
}

function catPrice(phase) {
  return card(
    "Кот в мешке",
    text("p", "lead", phase.theme),
    playerLine(phase.player, "", ` выбирает цену: ${phase.options.map(score).join(" или ")}`),
  );
}

function auction(phase) {
  const previous = stage.querySelector(".bid")?.textContent;
  const bid = score(phase.high_bid);
  return card(
    "Аукцион",
    text("p", "lead", phase.theme),
    ...(phase.leader === null
      ? [text("p", "status", "Ставок ещё нет")]
      : [
          text("p", `bid ${bid === previous ? "" : "fresh"}`, bid),
          playerLine(phase.leader, "Больше всех ставит ", phase.all_in ? ", ва-банк" : ""),
        ]),
    playerLine(phase.turn, "Ставку делает "),
  );
}

function question(phase) {
  const { question, answer, comment } = phase;
  const hasAnswerMedia = Object.keys(phase.answer_media ?? {}).length > 0;
  const media = mediaNodes(hasAnswerMedia ? phase.answer_media : question.media, phase.type);
  const answerer = ["answering", "final_judging"].includes(phase.type) ? phase.player : null;
  const look = {
    buzzing: "open",
    answering: "answered",
    final_judging: "answered",
    reveal: phase.attempts?.some((a) => a.correct) ? "right" : "",
  };
  const revealed = stage.querySelector(".answer") !== null;
  return el(
    "section",
    {
      className: `question ${look[phase.type] ?? ""}`,
      style: answerer === null ? "" : `--who: ${colorOf(answerer)}`,
    },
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
      answer === undefined ? null : text("p", `answer ${revealed ? "" : "fresh"}`, answer),
      comment ? text("p", "comment", comment) : null,
    ),
    el(
      "div",
      {},
      phase.type === "answering"
        ? playerLine(phase.player, "Отвечает ")
        : text("p", "status", questionStatus(phase)),
      timerBar(),
    ),
  );
}

/** Playing elements by source, so that a redraw does not restart them. */
let mediaElements = new Map();

/** Image, audio and video of a question. Sound pauses while somebody is answering. */
function mediaNodes(media, phase) {
  const playing = (view.game.media_playing || phase === "reveal") && !view.game.paused;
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
        // The size is known only now, so the words may need another size.
        onload: fitAll,
        onloadedmetadata: fitAll,
        onplaying: () => log(`playing: ${media[kind]}`),
        onended: reportClips,
        onerror: ({ currentTarget }) => {
          showError(`Не удалось показать файл «${media[kind]}»`);
          finish(currentTarget);
        },
      });
    kept.set(src, node);
    nodes.push(node);
    if (kind === "audio") nodes.push(soundWave(playing));
    if (kind !== "image") queueMicrotask(() => (playing ? play(node) : node.pause()));
  }
  mediaElements = kept;
  return nodes;
}

/** Clips that failed or got stuck: there is nothing to wait for. */
const finished = new WeakSet();
function finish(node) {
  finished.add(node);
  reportClips();
}

/** The question's timer starts when every clip has been played or cannot be. */
function reportClips() {
  if (!view?.game?.media_playing || view.game.paused) return;
  const clips = [...mediaElements.values()].filter((node) => node.tagName !== "IMG");
  if (clips.every((node) => node.ended || finished.has(node))) call("media_finished");
}

const STUCK_SECONDS = 8;
/** Where each clip was a second ago and for how long it has not moved. */
const progress = new WeakMap();
setInterval(() => {
  if (!view?.game?.media_playing || view.game.paused) return;
  for (const node of mediaElements.values()) {
    if (node.tagName === "IMG" || node.ended || finished.has(node)) continue;
    const last = progress.get(node);
    const still = last?.time === node.currentTime ? last.still + 1 : 0;
    progress.set(node, { time: node.currentTime, still });
    if (still >= STUCK_SECONDS) {
      showError("Ролик не играет, время пошло без него");
      finish(node);
    }
  }
}, 1000);

const LEVELS = [0.3, 0.55, 0.85, 0.5, 1, 0.65, 0.9, 0.45, 0.7, 0.35];

function soundWave(playing) {
  return el(
    "div",
    { className: `sound ${playing ? "playing" : ""}`, ariaLabel: "Звук" },
    ...LEVELS.map((level, i) => el("i", { style: `--level: ${level}; --i: ${i}` })),
  );
}

function play(node) {
  if (node.ended || finished.has(node)) return;
  node.play().catch((error) => {
    // A pause right after the start is not a failure.
    if (error.name === "AbortError") return;
    // A file that cannot be shown has already reported itself.
    if (!finished.has(node)) showError("Не удалось включить звук или видео");
    finish(node);
  });
}

function questionStatus(phase) {
  switch (phase.type) {
    case "reading":
      return "Слушаем вопрос";
    case "buzzing":
      return view.game.media_playing ? "Жмите, как только узнаете ответ" : "Знаете ответ? Жмите!";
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
  return card(
    view.game.round.name,
    themeList(phase.themes),
    playerLine(phase.player, "", " убирает тему"),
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
    el(
      "h1",
      {},
      text("small", "", title),
      text("span", `winner ${names(phase.winners).length > 14 ? "many" : ""}`, names(phase.winners)),
    ),
    el(
      "ol",
      { className: ranked.length > 5 ? "many" : "", style: `--rows: ${Math.ceil(ranked.length / 2)}` },
      ...ranked.map((player, i) =>
        el(
          "li",
          {
            className: phase.winners.includes(player.id) ? "lead" : "",
            style: `--who: ${colorOf(player.id)}; --i: ${i}`,
          },
          face(player),
          text("span", "name", player.name),
          text("span", "score", score(player.score)),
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
  if (player.locked_ms > 0) return ["false_start", "Фальстарт"];
  if (phase.type === "choosing" && phase.player === player.id) return ["turn", "Выбирает"];
  if (["cat_recipient", "cat_price", "final_themes"].includes(phase.type)) {
    if ((phase.player ?? phase.from) === player.id) return ["turn", "Решает"];
  }
  if (player.active && ["final_bets", "final_answers"].includes(phase.type)) {
    if (!phase.waiting.includes(player.id)) return ["turn", "Готово"];
    return ["", phase.type === "final_bets" ? "Делает ставку" : "Пишет ответ"];
  }
  if (phase.type === "auction") {
    if (phase.turn === player.id) return ["turn", "Делает ставку"];
    if (phase.leader === player.id) return ["", `Ставка ${score(phase.high_bid)}`];
    if (phase.out.includes(player.id)) return ["wrong", "Не торгуется"];
  }
  if (!player.active) return ["out", "Не участвует"];
  return ["", ""];
}

function playerCard(player) {
  const [status, caption] = playerStatus(player);
  const online = view.players.find((p) => p.id === player.id)?.connected ?? false;
  const node = el(
    "div",
    {
      className: `player ${status} ${online ? "" : "offline"}`,
      style: `--who: ${colorOf(player.id)}`,
    },
    face(player),
    text("span", online && !caption ? "name alone" : "name", player.name),
    text("span", "note", online ? caption : "Нет связи"),
    text("span", `score ${player.score < 0 ? "minus" : ""}`, ""),
  );
  node.dataset.player = player.id;
  return node;
}

const calm = matchMedia("(prefers-reduced-motion: reduce)");
const COUNT_MS = 900;

/** Starts counting scores that have changed and shows by how much. */
function countScores() {
  const now = performance.now();
  for (const { id, score: target } of view.game.players) {
    const old = shownScores.get(id);
    if (old?.to === target) continue;
    const from = old && !calm.matches ? old.value : target;
    shownScores.set(id, { from, to: target, value: from, since: now, delta: old ? target - old.to : 0 });
  }
  paintScores();
}

let counting = 0;
function paintScores() {
  cancelAnimationFrame(counting);
  const now = performance.now();
  let running = false;
  for (const node of playersBar.children) {
    const shown = shownScores.get(Number(node.dataset.player));
    if (!shown) continue;
    const age = now - shown.since;
    const progress = Math.min(age / COUNT_MS, 1);
    shown.value = Math.round(shown.from + (shown.to - shown.from) * (1 - (1 - progress) ** 3));
    node.querySelector(".score").textContent = score(shown.value);
    running ||= progress < 1;
    // A redraw replaces the card, so the badge continues from the same moment.
    if (shown.delta && age < 1900 && !node.querySelector(".delta")) {
      const badge = text("span", `delta fresh ${shown.delta < 0 ? "minus" : ""}`, signed(shown.delta));
      badge.style.animationDelay = `${-age}ms`;
      node.append(badge);
    }
  }
  if (running) counting = requestAnimationFrame(paintScores);
}

// Updates

/** Name of the current screen: an update within the same screen must not replay its entrance. */
function sceneOf(game) {
  if (!game) return "lobby";
  const { type } = game.phase;
  if (screens[type] !== question) return `${type} ${game.round.index}`;
  return `question ${game.phase.question.theme} ${game.phase.question.price} ${game.phase.question.text}`;
}

/** Where on the board the question was picked. */
function pickedCell(before, after) {
  if (before?.phase.type !== "choosing" || !after?.board) return null;
  for (const [row, theme] of before.board.entries()) {
    const column = theme.cells.findIndex((cell, i) => cell.played !== after.board[row]?.cells[i]?.played);
    if (column >= 0) return stage.querySelectorAll(".row")[row]?.querySelectorAll(".cell")[column];
  }
  return null;
}

/** The picked panel grows into the whole screen. */
function zoomFrom(rect, node) {
  if (calm.matches) return;
  const full = node.getBoundingClientRect();
  const start = `translate(${rect.left - full.left}px, ${rect.top - full.top}px) scale(${rect.width / full.width}, ${rect.height / full.height})`;
  node.style.transformOrigin = "0 0";
  node.animate(
    [
      { transform: start, opacity: 0.4 },
      { opacity: 1, offset: 0.35 },
      { transform: "none", opacity: 1 },
    ],
    { duration: 480, easing: "cubic-bezier(0.2, 0.9, 0.25, 1)" },
  );
}

function draw(before = view.game) {
  const { game } = view;
  const next = sceneOf(game);
  const entering = next !== scene;
  // The same file may be used in several questions and must play from the start.
  if (entering) mediaElements = new Map();
  const picked = entering ? pickedCell(before, game)?.getBoundingClientRect() : null;
  const node = game ? screens[game.phase.type](game.phase) : lobby();
  if (entering) node.classList.add("enter");
  if (entering && scene.startsWith("round_intro")) node.classList.add("deal");
  scene = next;

  document.body.dataset.light = lightOf(game);
  stage.replaceChildren(node);
  playersBar.hidden = !game || game.phase.type === "game_over";
  playersBar.className = game?.players.length > 5 ? "crowd" : "";
  playersBar.replaceChildren(...(game?.players.map(playerCard) ?? []));
  if (game) countScores();
  else shownScores.clear();
  $("pause").hidden = !game?.paused;
  if (entering) celebrate(game?.phase.type === "game_over");
  fitAll();
  if (picked) zoomFrom(picked, node);
  hostLost();
  reportClips();
}

function lightOf(game) {
  if (!game) return "0";
  return game.round.kind === "normal" ? String(game.round.index % 4) : "final";
}

function celebrate(on) {
  const pieces = on
    ? Array.from({ length: 70 }, (_, i) =>
        el("i", {
          style: `--x: ${Math.random() * 100}%; --who: ${COLORS[i % COLORS.length]}; --time: ${4 + Math.random() * 4}s; --wait: ${Math.random() * 6}s; --turn: ${Math.random() * 900}deg`,
        }),
      )
    : [];
  $("confetti").replaceChildren(...pieces);
}

/** Shrinks the font of a node until its box holds everything. */
function shrink(node, box = node) {
  node.style.fontSize = "";
  let size = parseFloat(getComputedStyle(node).fontSize);
  const smallest = size * 0.25;
  while (size > smallest && (box.scrollHeight > box.clientHeight + 1 || box.scrollWidth > box.clientWidth + 1)) {
    size *= 0.94;
    node.style.fontSize = `${size}px`;
  }
}

/** Packs have texts of any length and boards of any size. */
function fitAll() {
  for (const node of stage.querySelectorAll(".theme, .question .text")) shrink(node);
  for (const node of stage.querySelectorAll(".card .themes")) shrink(node, node.parentElement);
  const cells = [...stage.querySelectorAll(".cell")];
  if (!cells.length) return;
  // One size for all prices: the longest one decides.
  for (const cell of cells) cell.style.fontSize = "";
  const widest = Math.max(...cells.map((cell) => cell.textContent.length));
  const { clientWidth, clientHeight } = cells[0];
  const size = Math.min(
    parseFloat(getComputedStyle(cells[0]).fontSize),
    clientHeight * 0.8,
    (clientWidth * 0.86) / (widest * 0.42),
  );
  for (const cell of cells) cell.style.fontSize = `${size}px`;
}

addEventListener("resize", fitAll);
document.fonts.ready.then(fitAll);

function drawTimer() {
  const clock = stage.querySelector(".clock");
  const timer = view.game?.timer;
  if (!clock) return;
  clock.classList.toggle("idle", !timer);
  if (!timer) return;
  clock.classList.toggle("last", timer.remaining_ms <= 3000);
  clock.querySelector("b").textContent = Math.ceil(timer.remaining_ms / 1000);
  clock.querySelector("i").style.transform = `scaleX(${timer.remaining_ms / timer.total_ms})`;
}

function update(next) {
  // States may arrive out of order; an older one must not replace a newer one.
  if (next.seq <= seq) return;
  const before = view?.game;
  ({ seq, state: view, pack_dir: packDir } = next);
  if (view.host_connected) hostEntry = null;
  const key = JSON.stringify([view, packDir], (name, value) => {
    if (name === "timer" || name === "round_timer") return undefined;
    return name === "locked_ms" ? value > 0 : value;
  });
  if (key !== drawn) {
    drawn = key;
    draw(before);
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
