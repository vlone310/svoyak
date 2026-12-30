import { $, colorOf, Connection, element, initial, Panel } from "/common.js";

const PHASES = {
  reading: "Читайте вопрос. Нажатие сейчас считается фальстартом",
  open: "Игроки могут нажимать",
};
const BYE = {
  replaced: "Экран ведущего открыт на другом устройстве. Обновите страницу, чтобы вести отсюда.",
  room_closed: "Игра закончена.",
};

const connection = new Connection({
  hello: () => ({ type: "join_host", key: location.hash.slice(1) }),
  onStatus(online) {
    $("offline").hidden = online;
    $("host").inert = !online;
  },
  onMessage(message) {
    if (message.type === "host_state") return render(message);
    if (message.type === "join_error") {
      connection.stop();
      stop("Ссылка ведущего не подходит. Откройте её заново с компьютера, где запущена игра.");
    }
    if (message.type === "bye") stop(BYE[message.reason] ?? "Соединение закрыто.");
  },
});

addEventListener("hashchange", () => location.reload());

function stop(text) {
  $("host").hidden = true;
  $("offline").hidden = true;
  $("message").hidden = false;
  $("message").textContent = text;
}

const act = (action) => connection.send({ type: "host_action", ...action });
const main = new Panel($("actions"), { onAction: act });
const extra = new Panel($("extra"), { onAction: act });

function face(player) {
  const node = element("span", "face", initial(player.name));
  node.ariaHidden = "true";
  return node;
}

let countdown = 0;
/** Seconds left to press, so that the host does not have to look at the board. */
function showTime(phase) {
  clearTimeout(countdown);
  const left = connection.until(phase.closes_at);
  if (left <= 0) return;
  $("status").textContent = `${PHASES.open}, осталось ${Math.ceil(left / 1000)} с`;
  countdown = setTimeout(() => showTime(phase), left % 1000 || 1000);
}

function render({ phase, players, panel, revision }) {
  $("host").hidden = false;
  for (const field of ["title", "question", "answer", "note"]) {
    $(field).textContent = panel[field];
    $(field).hidden = !panel[field];
  }
  $("answer-box").hidden = !panel.answer;

  const answering = phase.name === "answering" ? players.find((p) => p.id === phase.player) : null;
  $("status").textContent = answering ? `Отвечает ${answering.name}` : PHASES[phase.name] ?? "";
  $("status").classList.toggle("live", Boolean(answering));
  clearTimeout(countdown);
  if (phase.name === "open" && phase.closes_at !== null) showTime(phase);
  if (answering) {
    $("status").style.setProperty("--who", colorOf(answering.id));
    $("status").prepend(face(answering));
  }

  // The badge already says who answers.
  if (answering && panel.note === `Отвечает ${answering.name}`) $("note").hidden = true;

  main.draw({ sections: panel.actions.length ? [{ title: "", actions: panel.actions }] : [] }, revision);
  extra.draw({ sections: panel.sections, input: panel.input }, revision);
  $("players").replaceChildren(
    ...players.map((player) => {
      const row = element("li", player.id === answering?.id ? "current" : player.connected ? "" : "away");
      row.style.setProperty("--who", colorOf(player.id));
      const name = player.connected ? player.name : `${player.name} (нет связи)`;
      row.append(face(player), element("span", "name", name), element("b", "", player.score.toLocaleString("ru").replace("-", "−")));
      return row;
    }),
  );
}
