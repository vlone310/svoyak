import { $, colorOf, Connection, initial, Panel } from "/common.js";

const ERRORS = {
  name_empty: "Введите имя.",
  name_too_long: "Имя слишком длинное, сократите его.",
  name_taken: "Такое имя уже есть. Добавьте букву или выберите другое.",
  room_full: "В комнате больше нет мест.",
};
const BYE = {
  replaced: "Игра открыта в другой вкладке.",
  removed: "Вы вышли из комнаты.",
  room_closed: "Игра закончена. Спасибо!",
};

const storageKey = `svoyak:${location.pathname.toUpperCase()}`;
let saved = load();
let me = null;
let state = null;
let pressedNow = false;
let redraw = 0;
let panelHiddenAt = -Infinity;

function load() {
  try {
    return JSON.parse(localStorage.getItem(storageKey));
  } catch {
    return null;
  }
}

function save(value) {
  saved = value;
  try {
    if (value) localStorage.setItem(storageKey, JSON.stringify(value));
    else localStorage.removeItem(storageKey);
  } catch {
    // Private mode: the place is kept while the tab is open.
  }
}

const connection = new Connection({
  hello: () => saved && { type: "join", ...saved },
  onStatus(online) {
    $("offline").hidden = online;
    render();
  },
  onMessage(message) {
    switch (message.type) {
      case "welcome":
        me = message.player;
        save({ name: message.name, token: message.token });
        $("me").textContent = message.name;
        $("face").textContent = initial(message.name);
        document.documentElement.style.setProperty("--who", colorOf(me));
        show("game");
        break;
      case "join_error":
        $("name").value ||= saved?.name ?? "";
        save(null);
        $("join-error").textContent = ERRORS[message.reason] ?? "Не удалось войти.";
        show("join");
        break;
      case "state":
        state = message;
        pressedNow = false;
        render();
        break;
      case "bye":
        if (message.reason !== "replaced") save(null);
        me = null;
        $("offline").hidden = true;
        $("bye-text").textContent = BYE[message.reason];
        $("again").hidden = message.reason === "room_closed";
        show("bye");
        break;
    }
  },
});

const panel = new Panel($("panel"), {
  onAction: (action) => connection.send({ type: "player_action", ...action }),
  onDraft: (draft) => connection.send({ type: "player_draft", ...draft }),
});

function show(screen) {
  delete document.body.dataset.look;
  $("join").hidden = screen !== "join";
  $("game").hidden = screen !== "game";
  $("bye").hidden = screen !== "bye";
}

if (!saved) show("join");

$("join").addEventListener("submit", (event) => {
  event.preventDefault();
  const name = $("name").value.trim();
  if (!name) return;
  $("join-error").textContent = connection.online ? "" : "Нет связи с игрой. Проверьте, что телефон в той же сети Wi-Fi.";
  connection.send({ type: "join", name, token: null });
});

$("again").addEventListener("click", () => location.reload());

$("leave").addEventListener("click", () => {
  if (confirm("Выйти из игры? Вернуться на своё место можно под тем же именем.")) connection.send({ type: "leave" });
});

function press(event) {
  if (!me || !state || state.panel || !connection.online) return;
  const now = performance.now();
  // The second half of a double tap on a panel must not become a false start.
  if (now - panelHiddenAt < 500) return;
  // The moment of the touch is more precise than when the handler got to it.
  const touched = Math.abs(now - event.timeStamp) < 1000 ? event.timeStamp : now;
  connection.send({ type: "press", at: connection.toServer(touched) });
  if ($("buzz").dataset.look === "open") {
    pressedNow = true;
    navigator.vibrate?.(40);
    render();
  }
}

$("buzz").addEventListener("pointerdown", (event) => {
  event.preventDefault();
  press(event);
});
$("buzz").addEventListener("contextmenu", (event) => event.preventDefault());
addEventListener("keydown", (event) => {
  if (event.repeat || $("game").hidden || (event.code !== "Space" && event.code !== "Enter")) return;
  if (state?.panel || event.target.id === "leave") return;
  event.preventDefault();
  press(event);
});

function paint(look, label, hint) {
  $("buzz").dataset.look = document.body.dataset.look = look;
  $("label").textContent = label;
  $("hint").textContent = hint;
}

/** Redraw when the server's clock reaches the nearest of these moments. */
function redrawAt(...times) {
  const waits = times.filter((t) => t !== null).map((t) => connection.until(t)).filter((wait) => wait > 0);
  if (waits.length) redraw = setTimeout(render, Math.min(...waits));
}

function render() {
  clearTimeout(redraw);
  if (!me || !state) return;
  const { phase, you, players } = state;
  const score = players.find((p) => p.id === me)?.score ?? 0;
  $("score").textContent = score.toLocaleString("ru").replace("-", "−");
  $("score").classList.toggle("minus", score < 0);

  $("game").classList.toggle("with-panel", Boolean(state.panel));
  if (!state.panel && !$("panel").hidden) panelHiddenAt = performance.now();
  $("panel").hidden = !state.panel;
  $("panel").inert = !connection.online;
  $("buzz").hidden = $("hint").hidden = Boolean(state.panel);
  if (state.panel) {
    delete document.body.dataset.look;
    return panel.draw(state.panel, state.revision);
  }

  if (!connection.online) return paint("idle", "Нет связи", "");

  if (phase.name === "answering") {
    if (phase.player === me) return paint("mine", "Отвечайте!", "Говорите вслух, ведущий слушает");
    const name = players.find((p) => p.id === phase.player)?.name ?? "другой игрок";
    return paint("idle", "Ждите", `Отвечает ${name}`);
  }
  if (phase.name === "idle") return paint("idle", "Ждите", "Скоро следующий вопрос");
  if (you.excluded) return paint("idle", "Ждите", "Вы уже отвечали на этот вопрос");

  const locked = you.locked_until === null ? 0 : connection.until(you.locked_until);
  if (locked > 0) {
    redraw = setTimeout(render, Math.min(locked, locked % 1000 || 1000));
    return paint("locked", String(Math.ceil(locked / 1000)), "Фальстарт! Кнопка заблокирована");
  }
  const lit = phase.name === "open" && connection.until(phase.open_at) <= 0;
  if (!lit) {
    if (phase.name === "open") {
      redrawAt(phase.open_at);
      if ($("buzz").dataset.look !== "reading") return paint("idle", "Готовьтесь", "");
    }
    return paint("reading", "Слушайте", "Нажмёте раньше сигнала, и кнопка заблокируется");
  }
  if (you.pressed || pressedNow) return paint("pressed", "Нажато", "Определяем, кто первый");
  if (phase.closes_at !== null && connection.until(phase.closes_at) <= 0) return paint("idle", "Ждите", "Время вышло");
  if (phase.closes_at === null) return paint("open", "Жми!", "Нажмите, как только узнаете ответ");
  const left = connection.until(phase.closes_at);
  redraw = setTimeout(render, left % 1000 || 1000);
  paint("open", "Жми!", `Осталось ${Math.ceil(left / 1000)} с`);
}
