// Pack editor. The window edits a copy of the pack, Rust stores and checks it.
const { invoke, convertFileSrc } = window.__TAURI__.core;

const $ = (id) => document.getElementById(id);
const SAVE_DELAY = 500;

let pack;
/** Folder of the pack; a new pack gets it on the first save. */
let folder = new URLSearchParams(location.search).get("pack");
const created = folder === null;
/** Full path of that folder, for showing media. */
let dir = null;
let problems = [];
/** What is open: { section: "pack" | "rounds" | "final" | "tiebreak", round }. */
let view = { section: "pack", round: null };
/** Open question: { theme, question }. */
let selected = null;
/** Problem the "next problem" button showed last. */
let visited = null;

function el(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(props)) {
    if (key.startsWith("aria-") || key.startsWith("data-")) node.setAttribute(key, value);
    else node[key] = value;
  }
  node.append(...children.filter((child) => child !== null && child !== undefined));
  return node;
}
const button = (textContent, onclick, props = {}) =>
  el("button", { type: "button", textContent, onclick, ...props });

// ---- Saving ----

let saveTimer = null;
let saving = Promise.resolve(true);

/** Every edit goes through here. */
function changed() {
  setStatus("Сохраняем…");
  clearTimeout(saveTimer);
  saveTimer = setTimeout(save, SAVE_DELAY);
}

/** Saves run one after another: the first one decides the folder of a new pack. */
function save() {
  clearTimeout(saveTimer);
  saveTimer = null;
  saving = saving.then(async () => {
    try {
      const saved = await invoke("save_pack", { folder, pack });
      if (folder !== saved.folder) {
        folder = saved.folder;
        history.replaceState(null, "", `?pack=${encodeURIComponent(folder)}`);
      }
      dir = saved.dir;
      problems = saved.problems;
      $("problems").hidden = false;
      showProblems();
      if (saveTimer === null) setStatus("Сохранено");
      return true;
    } catch (error) {
      setStatus(sentence(error), true);
      return false;
    }
  });
  return saving;
}

function setStatus(text, failed = false) {
  $("status").textContent = text;
  $("status").classList.toggle("failed", failed);
}
const sentence = (error) => {
  const text = String(error);
  return text[0].toUpperCase() + text.slice(1);
};

let toastTimer;
function showToast(message, undo) {
  $("toast").replaceChildren(
    message,
    undo ? button("Вернуть", undo) : button("Закрыть", () => ($("toast").hidden = true)),
  );
  $("toast").hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => ($("toast").hidden = true), 8000);
}

/** Runs a deletion that can be undone. */
function remove(message, action) {
  const before = { pack: structuredClone(pack), view: { ...view }, selected };
  action();
  render();
  changed();
  showToast(message, () => {
    ({ pack, view, selected } = before);
    $("toast").hidden = true;
    render();
    changed();
  });
}

function edit(action) {
  action();
  render();
  changed();
}

// ---- Pack data ----

const newQuestion = () => ({ text: "", answer: "", type: "normal" });
const newTheme = (questions) => ({ name: "", questions: Array.from({ length: questions }, newQuestion) });
const isBlank = (q) => !q.text && !q.answer && !Object.keys(q.media ?? {}).length;

function newRound() {
  const index = pack.rounds.length + 1;
  return {
    name: `Раунд ${index}`,
    prices: [1, 2, 3, 4, 5].map((n) => n * 100 * index),
    themes: Array.from({ length: 6 }, () => newTheme(5)),
  };
}

function themes() {
  if (view.section === "rounds") return pack.rounds[view.round].themes;
  if (view.section === "final") return pack.final?.themes ?? [];
  return pack.tiebreak ?? [];
}

/** Column prices of a round, including the ones the pack leaves to defaults. */
function columnPrices() {
  const step = view.section === "rounds" ? 100 * (view.round + 1) : 100;
  const own = view.section === "rounds" ? (pack.rounds[view.round].prices ?? []) : [];
  const count = Math.max(own.length, ...themes().map((t) => t.questions.length));
  return Array.from({ length: count }, (_, i) => own[i] ?? step * (i + 1));
}
const priceOf = (question, index) =>
  view.section === "final" ? null : (question.price ?? columnPrices()[index]);

/** Empty optional fields are left out of the pack. */
function setOptional(target, key, value) {
  const empty = value === null || value === "" || (Array.isArray(value) && !value.length);
  if (empty) delete target[key];
  else target[key] = value;
}

function move(list, from, to) {
  list.splice(to, 0, ...list.splice(from, 1));
}

// ---- Problems ----

const keyOf = (section, round, theme, question) =>
  [section, round, theme, question].map((part) => part ?? "").join(".");
const problemKey = ({ at }) => keyOf(at.section, at.round, at.theme, at.question);
const cellKey = (theme, question) => keyOf(view.section, view.round, theme, question);

/** Marks problems without rebuilding fields, so typing is never interrupted. */
function showProblems() {
  const keys = new Set(problems.map(problemKey));
  for (const node of document.querySelectorAll(".cell[data-key]")) {
    node.classList.toggle("bad", keys.has(node.dataset.key) && !node.classList.contains("blank"));
  }
  for (const list of document.querySelectorAll(".issues")) {
    const own = problems.filter((problem) => {
      const { section, round, theme } = problem.at;
      if (list.dataset.key) return problemKey(problem) === list.dataset.key;
      return section === view.section && round === view.round && theme === null;
    });
    list.replaceChildren(
      ...own.map(({ at, place, message }) => {
        // Pack fields are named by their place, everything else shows problems next to itself.
        const field = at.section === "pack" ? TIMERS.find(([key]) => place.endsWith(`.${key}`))?.[1] : null;
        return el("li", { textContent: field ? `${field}: ${message}` : sentence(message) });
      }),
    );
    list.hidden = !own.length;
  }
  const count = problems.length;
  $("problems").textContent = count ? `Осталось доделать: ${count}` : "Пак готов к игре";
  $("problems").disabled = !count;
}

/** Opens the problem after the current place, going around the pack. */
function nextProblem() {
  if (!problems.length) return;
  const here = selected ? cellKey(selected.theme, selected.question) : visited;
  const current = problems.findLastIndex((problem) => problemKey(problem) === here);
  const problem = problems[(current + 1) % problems.length];
  const { at } = problem;
  visited = problemKey(problem);
  view = { section: at.section, round: at.round };
  selected = at.question === null ? null : { theme: at.theme, question: at.question };
  render();
  const place = selected ? "#panel textarea" : at.theme === null ? "#main input" : ".theme input";
  const fields = document.querySelectorAll(place);
  fields[selected || at.theme === null ? 0 : at.theme]?.focus();
}

// ---- Fields ----

function field(label, input, hint) {
  return el("label", { className: "field" }, label, input, hint ? el("small", { textContent: hint }) : null);
}

function textInput(value, onChange, props = {}) {
  const { tag = "input", ...rest } = props;
  return el(tag, {
    value: value ?? "",
    ...rest,
    oninput: (event) => {
      onChange(event.target.value);
      changed();
    },
  });
}
const textArea = (value, onChange, props = {}) => textInput(value, onChange, { tag: "textarea", ...props });

/** Whole or fractional number; an empty field means null. */
function numberInput(value, onChange, props = {}) {
  const whole = !props.step;
  const parse = (text) => {
    const number = Number(text.replace(",", "."));
    if (text.trim() === "" || !Number.isFinite(number)) return null;
    const limited = Math.min(Math.max(number, -1e9), 1e9);
    return whole ? Math.trunc(limited) : limited;
  };
  return textInput(value, (text) => onChange(parse(text)), { type: "number", ...props });
}

function checkbox(label, checked, onChange) {
  const input = el("input", {
    type: "checkbox",
    checked,
    onchange: () => {
      onChange(input.checked);
      changed();
    },
  });
  return el("label", { className: "check" }, input, label);
}

const MEDIA = [
  ["image", "Картинка", "image/*"],
  ["audio", "Звук", "audio/*"],
  ["video", "Видео", "video/*"],
];

function mediaField(legend, question, key) {
  const media = question[key] ?? {};
  const set = (kind, file) => {
    const next = { ...question[key] };
    setOptional(next, kind, file);
    if (Object.keys(next).length) question[key] = next;
    else delete question[key];
  };
  const items = MEDIA.map(([kind, label, accept]) => {
    if (media[kind]) {
      const drop = button("Убрать", () => edit(() => set(kind, null)), { className: "plain" });
      drop.setAttribute("aria-label", `Убрать: ${media[kind]}`);
      return el("div", { className: "file" }, el("span", { textContent: media[kind], title: media[kind] }), drop);
    }
    const input = el("input", { type: "file", accept });
    input.onchange = async () => {
      const [file] = input.files;
      if (!file) return;
      const name = await upload(file);
      if (name) edit(() => set(kind, name));
    };
    return el("label", {}, label, input);
  });
  return el(
    "fieldset",
    { className: "group" },
    el("legend", { textContent: legend }),
    el("div", { className: "media" }, ...items),
    ...MEDIA.filter(([kind]) => media[kind] && dir).map(([kind, label]) => preview(kind, label, media[kind])),
  );
}

function preview(kind, label, file) {
  const src = convertFileSrc(`${dir}/${file}`);
  return kind === "image"
    ? el("img", { className: "preview", src, alt: label })
    : el(kind, { className: "preview", src, controls: true, preload: "metadata" });
}

async function upload(file) {
  // A new pack has no folder until it is saved.
  if (folder === null && !(await save())) return null;
  try {
    return await invoke("add_media", await file.arrayBuffer(), {
      headers: { folder: encodeURIComponent(folder), name: encodeURIComponent(file.name) },
    });
  } catch (error) {
    showToast(sentence(error));
    return null;
  }
}

// ---- Screens ----

function open(section, round = null) {
  view = { section, round };
  selected = null;
  render();
}

function render() {
  renderSections();
  renderMain();
  renderPanel();
  showProblems();
}

function renderTitle() {
  $("title").textContent = pack.title || "Новый пак";
}

function renderSections() {
  renderTitle();
  const link = (label, section, round = null) =>
    button(label, () => open(section, round), {
      "aria-current": String(view.section === section && view.round === round),
    });
  $("sections").replaceChildren(
    link("Пак и правила", "pack"),
    ...pack.rounds.map((round, index) => link(round.name || `Раунд ${index + 1}`, "rounds", index)),
    button("Добавить раунд", () =>
      edit(() => {
        pack.rounds.push(newRound());
        view = { section: "rounds", round: pack.rounds.length - 1 };
        selected = null;
      }), { className: "add" }),
    link("Финал", "final"),
    link("Перестрелка", "tiebreak"),
  );
}

function renderMain() {
  const screens = { pack: packScreen, rounds: roundScreen, final: finalScreen, tiebreak: tiebreakScreen };
  const main = $("main");
  const scroll = [main.scrollLeft, main.scrollTop];
  const place = `${view.section}.${view.round}`;
  main.replaceChildren(...screens[view.section]());
  if (main.dataset.place === place) main.scrollTo(...scroll);
  else main.scrollTo(0, 0);
  main.dataset.place = place;
}

const issues = (key = "") => el("ul", { className: "issues", hidden: true, "data-key": key });

const TIMERS = [
  ["choose", "Выбор вопроса"],
  ["reading", "Чтение вопроса", "сам"],
  ["buzz", "Раздумье до кнопки"],
  ["answer", "Ответ"],
  ["reveal", "Показ ответа"],
  ["false_start", "Блокировка за фальстарт"],
  ["cat", "Передача кота в мешке"],
  ["auction", "Ход на аукционе"],
  ["intro", "Заставка раунда"],
  ["round", "Весь раунд"],
  ["final_theme", "Финал: убрать тему"],
  ["final_bet", "Финал: ставка"],
  ["final_answer", "Финал: ответ"],
];

function packScreen() {
  const { rules } = pack;
  const starter = el(
    "select",
    {
      onchange: (event) => {
        rules.round_starter = event.target.value;
        changed();
      },
    },
    el("option", { value: "lowest_score", textContent: "Отстающий" }),
    el("option", { value: "last_chooser", textContent: "Кто выбирал последним" }),
  );
  starter.value = rules.round_starter;
  const title = textInput(pack.title, (value) => {
    pack.title = value;
    renderTitle();
  });
  return [
    el(
      "div",
      { className: "form" },
      issues(),
      field("Название", title),
      field("Автор", textInput(pack.author, (value) => setOptional(pack, "author", value))),
      field("Описание", textArea(pack.description, (value) => setOptional(pack, "description", value))),
      el("h2", { textContent: "Правила" }),
      checkbox("Снимать очки за неверный ответ", rules.wrong_answer_penalty, (on) => (rules.wrong_answer_penalty = on)),
      checkbox("Запоминать, кто нажал следующим, пока отвечает другой", rules.queue_presses, (on) => (rules.queue_presses = on)),
      checkbox("Фальстарт: кнопки закрыты, пока вопрос читают или играет ролик", rules.false_starts, (on) => (rules.false_starts = on)),
      checkbox("Кота в мешке можно оставить себе", rules.cat_to_self, (on) => (rules.cat_to_self = on)),
      field("Кто начинает второй и следующие раунды", starter),
      field(
        "Шаг ставки на аукционе",
        numberInput(rules.auction_step, (value) => (rules.auction_step = value), { min: 1 }),
        "Если не задан, подбирается по ценам раунда.",
      ),
      el("h2", { textContent: "Таймеры, в секундах" }),
      el("p", { className: "field" }, "Пустое поле отключает таймер: дальше ведёт ведущий или игрок. Время на чтение, если его не задать, считается по длине вопроса и добавляется к раздумью."),
      el(
        "div",
        { className: "timers" },
        ...TIMERS.map(([key, label, empty]) =>
          el(
            "label",
            {},
            label,
            numberInput(rules.timers[key], (value) => (rules.timers[key] = value), {
              step: "any",
              min: 0.1,
              placeholder: empty ?? "нет",
            }),
          ),
        ),
      ),
    ),
  ];
}

function roundScreen() {
  const { round: index } = view;
  const round = pack.rounds[index];
  const name = textInput(
    round.name,
    (value) => {
      round.name = value;
      renderSections();
    },
    { placeholder: "Название раунда", "aria-label": "Название раунда" },
  );
  const shift = (to) => () =>
    edit(() => {
      move(pack.rounds, index, to);
      view.round = to;
    });
  const head = el(
    "div",
    { className: "head" },
    name,
    button("Раньше", shift(index - 1), { className: "plain", disabled: index === 0 }),
    button("Позже", shift(index + 1), { className: "plain", disabled: index === pack.rounds.length - 1 }),
    button(
      "Удалить раунд",
      () =>
        remove("Раунд удалён", () => {
          pack.rounds.splice(index, 1);
          view = { section: "pack", round: null };
          selected = null;
        }),
      { className: "plain" },
    ),
  );
  const addPrice = button("Добавить цену", () =>
    edit(() => {
      const prices = columnPrices();
      const step = prices.length > 1 ? prices.at(-1) - prices.at(-2) : 100 * (index + 1);
      round.prices = [...prices, (prices.at(-1) ?? 0) + Math.max(step, 1)];
      for (const theme of round.themes) {
        while (theme.questions.length < round.prices.length) theme.questions.push(newQuestion());
      }
    }),
  );
  return [head, issues(), grid(), el("div", { className: "below" }, addTheme(columnPrices().length || 5), addPrice)];
}

function finalScreen() {
  if (!pack.final) {
    return [
      emptyScreen(
        "Финал",
        "Игроки по очереди убирают темы, делают тайные ставки и письменно отвечают на один вопрос. Без финала партия кончится последним раундом.",
        "Добавить финал",
        () => (pack.final = { themes: Array.from({ length: 7 }, () => newTheme(1)) }),
      ),
    ];
  }
  return [
    el(
      "div",
      { className: "head" },
      el("h2", { textContent: "Финал" }),
      button(
        "Удалить финал",
        () =>
          remove("Финал удалён", () => {
            delete pack.final;
            selected = null;
          }),
        { className: "plain" },
      ),
    ),
    issues(),
    grid(),
    el("div", { className: "below" }, addTheme(1)),
  ];
}

function tiebreakScreen() {
  if (!pack.tiebreak?.length) {
    return [
      emptyScreen(
        "Перестрелка",
        "Если после финала у лидеров поровну очков, они играют ещё одну тему. Каждая следующая тема нужна на случай новой ничьей.",
        "Добавить тему",
        () => (pack.tiebreak = [newTheme(5)]),
      ),
    ];
  }
  return [
    el("div", { className: "head" }, el("h2", { textContent: "Перестрелка" })),
    issues(),
    grid(),
    el("div", { className: "below" }, addTheme(5)),
  ];
}

function emptyScreen(title, text, action, create) {
  return el(
    "div",
    { className: "empty" },
    el("h2", { textContent: title }),
    el("p", { textContent: text }),
    button(action, () => edit(create), { className: "primary" }),
  );
}

const addTheme = (questions) =>
  button("Добавить тему", () => {
    edit(() => themes().push(newTheme(questions)));
    [...document.querySelectorAll(".theme input")].at(-1)?.focus();
  });

function grid() {
  const isRound = view.section === "rounds";
  const isFinal = view.section === "final";
  const prices = isFinal ? [null] : columnPrices();
  const columns = Math.max(prices.length, 1);
  const node = el("div", { className: "grid" });
  node.style.setProperty("--cells", columns);
  if (isRound && prices.length) {
    node.append(
      el("span"),
      ...prices.map((price, column) =>
        numberInput(
          price,
          (value) => {
            const next = columnPrices();
            next[column] = value ?? 0;
            pack.rounds[view.round].prices = next;
            for (const cell of node.querySelectorAll(".cell[data-key]")) refreshCell(cell);
          },
          { className: "price", min: 1, "aria-label": `Цена ${column + 1}` },
        ),
      ),
    );
  }
  themes().forEach((theme, t) => {
    node.append(themeCell(theme, t));
    for (let q = 0; q < columns; q += 1) {
      if (q < theme.questions.length) node.append(questionCell(t, q));
      else if (q === theme.questions.length) {
        node.append(
          button(
            "Добавить",
            () => {
              theme.questions.push(newQuestion());
              select(t, q);
              changed();
            },
            { className: "cell add" },
          ),
        );
      } else node.append(el("span"));
    }
  });
  return node;
}

function themeCell(theme, index) {
  const list = themes();
  const shift = (to) => () =>
    edit(() => {
      move(list, index, to);
      selected = null;
    });
  const name = textInput(theme.name, (value) => (theme.name = value), {
    placeholder: `Тема ${index + 1}`,
    "aria-label": `Название темы ${index + 1}`,
  });
  const drop = () =>
    remove("Тема удалена", () => {
      list.splice(index, 1);
      selected = null;
      if (view.section === "tiebreak" && !list.length) delete pack.tiebreak;
    });
  return el(
    "div",
    { className: "theme" },
    name,
    issues(keyOf(view.section, view.round, index)),
    el(
      "div",
      {},
      button("↑", shift(index - 1), { className: "plain", disabled: index === 0, "aria-label": "Выше" }),
      button("↓", shift(index + 1), { className: "plain", disabled: index === list.length - 1, "aria-label": "Ниже" }),
      button("Удалить", drop, { className: "plain" }),
    ),
  );
}

const KINDS = { normal: "Обычный", cat: "Кот в мешке", auction: "Аукцион" };

function questionCell(theme, question) {
  const cell = button("", () => select(theme, question), {
    className: "cell",
    "data-key": cellKey(theme, question),
    "data-theme": theme,
    "data-question": question,
  });
  refreshCell(cell);
  return cell;
}

/** Fills the cell from the pack; it stays the same element and keeps focus. */
function refreshCell(cell) {
  const theme = Number(cell.dataset.theme);
  const index = Number(cell.dataset.question);
  const question = themes()[theme].questions[index];
  const price = priceOf(question, index);
  const kind = question.type !== "normal" ? KINDS[question.type] : null;
  const isOpen = selected?.theme === theme && selected?.question === index;
  cell.classList.toggle("blank", isBlank(question));
  cell.classList.toggle("selected", isOpen);
  cell.replaceChildren(
    el("b", { textContent: [price, kind].filter((part) => part !== null).join(" · ") }),
    el("span", { textContent: question.text || Object.values(question.media ?? {})[0] || "Пустой вопрос" }),
  );
}

function select(theme, question) {
  selected = theme === null ? null : { theme, question };
  renderMain();
  renderPanel();
  showProblems();
  $("panel").scrollTo(0, 0);
  $("panel").querySelector("textarea")?.focus();
}

function closePanel() {
  const cell = document.querySelector(".cell.selected");
  selected = null;
  cell?.classList.remove("selected");
  renderPanel();
  cell?.focus();
}

function renderPanel() {
  const panel = $("panel");
  panel.hidden = !selected;
  if (!selected) return panel.replaceChildren();

  const { theme: t, question: q } = selected;
  const theme = themes()[t];
  const question = theme.questions[q];
  const key = cellKey(t, q);
  const refresh = () => refreshCell(document.querySelector(`.cell[data-key="${key}"]`));
  const text = (name) => (value) => {
    question[name] = value;
    refresh();
  };
  const optional = (name) => (value) => {
    setOptional(question, name, value);
    refresh();
  };
  const price = priceOf(question, q);

  const next = nextQuestion(t, q);
  panel.replaceChildren(
    el(
      "header",
      {},
      el(
        "h2",
        {},
        theme.name || `Тема ${t + 1}`,
        price === null ? "" : el("b", { textContent: ` ${price}` }),
      ),
      button("Закрыть", closePanel, { className: "plain" }),
    ),
    issues(key),
    field("Вопрос", textArea(question.text, text("text"))),
    mediaField("Показать с вопросом", question, "media"),
    field("Правильный ответ", textInput(question.answer, text("answer"))),
    field(
      "Другие ответы, которые можно засчитать",
      textArea(question.accept?.join("\n"), (value) =>
        optional("accept")(value.split("\n").map((line) => line.trim()).filter(Boolean)),
      ),
      "По одному на строку, их видит ведущий.",
    ),
    ...(view.section === "rounds" ? [kindField(question, q, optional)] : []),
    ...(view.section === "final"
      ? []
      : [
          field(
            "Своя цена",
            numberInput(question.price, optional("price"), { min: 1, placeholder: columnPrices()[q] }),
          ),
        ]),
    field(
      "Время на этот вопрос, в секундах",
      numberInput(question.time, optional("time"), { step: "any", min: 0.1, placeholder: "как в правилах" }),
      question.media?.audio || question.media?.video ? "Отсчёт начнётся, когда ролик доиграет." : "Вместе с чтением вопроса.",
    ),
    field("Пояснение к ответу, для всех", textArea(question.comment, optional("comment"))),
    mediaField("Показать с ответом", question, "answer_media"),
    field("Подсказка ведущему", textArea(question.host_note, optional("host_note"))),
    el(
      "div",
      { className: "below" },
      button("Следующий вопрос", () => select(next.theme, next.question), { className: "primary", disabled: !next }),
      button(
        "Удалить вопрос",
        () =>
          remove("Вопрос удалён", () => {
            theme.questions.splice(q, 1);
            selected = null;
          }),
        { className: "plain" },
      ),
    ),
  );
}

function nextQuestion(theme, question) {
  const list = themes();
  if (question + 1 < list[theme].questions.length) return { theme, question: question + 1 };
  const next = list.findIndex((item, index) => index > theme && item.questions.length);
  return next < 0 ? null : { theme: next, question: 0 };
}

function kindField(question, index, optional) {
  const choose = (kind) =>
    edit(() => {
      question.type = kind;
      if (kind !== "cat") {
        delete question.cat_theme;
        delete question.cat_price;
      }
    });
  const choices = Object.entries(KINDS).map(([kind, label]) =>
    el(
      "label",
      {},
      el("input", { type: "radio", name: "kind", checked: question.type === kind, onchange: () => choose(kind) }),
      label,
    ),
  );
  const cat =
    question.type === "cat"
      ? [
          field(
            "Тема кота",
            textInput(question.cat_theme, optional("cat_theme"), {
              placeholder: themes()[selected.theme].name || "Как на табло",
            }),
          ),
          field(
            "Цена кота",
            numberInput(question.cat_price, optional("cat_price"), { min: 1 }),
            "Без неё игрок выберет наименьшую или наибольшую цену раунда.",
          ),
        ]
      : [];
  return el(
    "div",
    {},
    el(
      "fieldset",
      { className: "group" },
      el("legend", { textContent: "Тип вопроса" }),
      el("div", { className: "choices" }, ...choices),
    ),
    ...cat,
  );
}

/** The room keeps its own copy of the chosen pack, so it has to pick up the edits. */
async function reload() {
  const chosen = (await invoke("snapshot")).pack_dir;
  if (folder !== null && !problems.length && (created || chosen === dir)) {
    await invoke("choose_pack", { id: folder });
  }
}

// ---- Start ----

$("problems").onclick = nextProblem;
$("done").onclick = async () => {
  if (saveTimer !== null) save();
  if (!(await saving)) return;
  await reload().catch(() => {});
  location.href = "index.html";
};
addEventListener("keydown", (event) => {
  if (event.key === "Escape" && selected) closePanel();
});

try {
  ({ pack, problems, dir } = await invoke("load_pack", { folder }));
  if (folder === null) {
    pack.rounds.push(newRound());
    $("problems").hidden = true;
  }
  render();
  document.querySelector("#main input")?.focus();
} catch (error) {
  $("title").textContent = "Не удалось открыть пак";
  $("problems").hidden = true;
  $("main").replaceChildren(
    el(
      "div",
      { className: "empty" },
      el("p", { textContent: sentence(error) }),
      button("К списку паков", () => (location.href = "index.html"), { className: "primary" }),
    ),
  );
  $("done").hidden = true;
}
