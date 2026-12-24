import { $, Connection } from "/common.js";

const PHASES = {
  idle: "Кнопки погашены",
  reading: "Читайте вопрос. Нажатие сейчас считается фальстартом",
  open: "Кнопки горят, ждём первого",
};
const BYE = {
  replaced: "Экран ведущего открыт на другом устройстве. Обновите страницу, чтобы вести отсюда.",
  room_closed: "Игра закончена.",
};

const connection = new Connection({
  hello: () => ({ type: "join_host", key: location.hash.slice(1) }),
  onStatus(online) {
    $("offline").hidden = online;
    for (const button of $("actions").children) button.disabled = !online;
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

function element(tag, className, text) {
  const node = document.createElement(tag);
  node.className = className;
  node.textContent = text;
  return node;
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

  $("actions").replaceChildren(
    ...panel.actions.map(({ id, label, style }) => {
      const button = element("button", `action ${style}`, label);
      button.addEventListener("click", () => connection.send({ type: "host_action", id, revision }));
      return button;
    }),
  );
  $("players").replaceChildren(
    ...players.map((player) => {
      const row = element("li", player.id === answering?.id ? "current" : "", "");
      const name = player.connected ? player.name : `${player.name} (нет связи)`;
      row.append(element("span", "", name), element("b", "", player.score.toLocaleString("ru")));
      return row;
    }),
  );
}
