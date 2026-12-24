// Pack list: choosing a pack and importing SIGame packs.
import { el, showError, text } from "./dom.js";

const { invoke } = window.__TAURI__.core;
const dialog = document.getElementById("packs");
/** Only this part is redrawn: an error message lives next to it in the dialog. */
const content = document.getElementById("pack-list");
let report = null;
let importing = false;

export async function openPacks() {
  report = null;
  if (await draw()) dialog.showModal();
}

async function draw() {
  try {
    render(await invoke("packs"));
    return true;
  } catch (error) {
    showError(error);
    return false;
  }
}

function render(packs) {
  content.replaceChildren(
    el(
      "header",
      {},
      text("h2", "", "Паки вопросов"),
      el("button", { className: "quiet", textContent: "Закрыть", onclick: () => dialog.close() }),
    ),
    ...(report ? [reportView()] : []),
    el("ul", { className: "scroll" }, ...packs.map(packRow)),
    el(
      "footer",
      {},
      el("button", {
        className: "quiet",
        textContent: "Создать пак",
        onclick: () => (location.href = "editor.html"),
      }),
      el("button", {
        className: "quiet",
        disabled: importing,
        textContent: importing ? "Импортируем…" : "Импортировать пак SIGame",
        onclick: importSiq,
      }),
      el("button", {
        className: "quiet",
        textContent: "Открыть папку с паками",
        onclick: () => invoke("open_packs_folder").catch(showError),
      }),
    ),
  );
}

function packRow(pack) {
  const about = [
    pack.author,
    `раундов: ${pack.rounds}, вопросов: ${pack.questions}`,
    pack.description,
  ].filter(Boolean);
  return el(
    "li",
    { className: pack.error ? "pack broken" : "pack" },
    el("div", {}, text("h3", "", pack.title), text("p", "about", pack.error ?? about.join(" · "))),
    pack.editable
      ? el("button", {
          className: "quiet edit",
          textContent: "Изменить",
          onclick: () => (location.href = `editor.html?pack=${encodeURIComponent(pack.id)}`),
        })
      : null,
    pack.error
      ? null
      : el("button", {
          className: "quiet",
          textContent: "Играть",
          onclick: async () => {
            try {
              await invoke("choose_pack", { id: pack.id });
              dialog.close();
            } catch (error) {
              showError(error);
            }
          },
        }),
  );
}

function reportView() {
  const { title, warnings } = report;
  return el(
    "section",
    { className: "report" },
    text(
      "h3",
      "",
      warnings.length
        ? `Пак «${title}» добавлен, но перенеслось не всё`
        : `Пак «${title}» добавлен`,
    ),
    el("ul", {}, ...warnings.map(({ place, message }) => text("li", "", `${place}: ${message}`))),
  );
}

async function importSiq() {
  report = null;
  importing = true;
  await draw();
  try {
    report = (await invoke("import_siq")) ?? report;
  } catch (error) {
    showError(error);
  } finally {
    importing = false;
    await draw();
  }
}
