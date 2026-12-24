// Makes a pack in the editor of the running app the way a person would: with
// clicks, pasting and the system file dialog. macOS has no WebDriver for apps,
// so the window is driven through accessibility.
//
// Usage: editor-macos.js <picture>
const app = Application.currentApplication();
app.includeStandardAdditions = true;
const events = Application("System Events");
const board = events.processes.byName("svoyak-desktop");

/** Every element of the window as { element, role, subrole, label }. */
function elements() {
  const found = [];
  const visit = (element) => {
    const info = { element, role: "", subrole: "", label: "" };
    try {
      info.role = element.role();
      info.subrole = element.subrole() ?? "";
      info.label = [element.name(), element.description()].filter(Boolean).join(" ");
      if (info.role === "AXStaticText") info.label += element.value();
    } catch {
      // The page redrew this element.
    }
    found.push(info);
    let children = [];
    try {
      children = element.uiElements();
    } catch {
      return;
    }
    children.forEach(visit);
  };
  board.windows().forEach(visit);
  return found;
}

function find(what, matches) {
  let seen = [];
  for (let attempt = 0; attempt < 15; attempt += 1) {
    seen = elements();
    const match = seen.find(matches);
    if (match) return match.element;
    delay(1);
  }
  console.log(seen.map((e) => `${e.role} ${e.subrole} ${e.label}`).join("\n"));
  throw new Error(`not found: ${what}`);
}

const click = (element) => element.actions.byName("AXPress").perform();
const button = (label) => find(label, (e) => e.role === "AXButton" && e.label.includes(label));

function paste(text) {
  app.setTheClipboardTo(text);
  events.keystroke("v", { using: "command down" });
  delay(0.5);
}

function run([picture]) {
  board.frontmost = true;
  click(button("Выбрать пак"));
  click(button("Создать пак"));

  // The editor puts the cursor into the title.
  button("Пак и правила");
  paste("Пак с Mac");
  click(button("Раунд 1"));
  click(button("Пустой вопрос"));
  button("Следующий вопрос");
  paste("Что на картинке?");

  click(find("file field", (e) => e.subrole === "AXFileUploadButton"));
  delay(3);
  events.keystroke("g", { using: ["command down", "shift down"] });
  delay(2);
  paste(picture);
  events.keyCode(36);
  delay(2);
  events.keyCode(36);

  button("Убрать");
  click(button("Готово"));
  button("Выбрать пак");
}
