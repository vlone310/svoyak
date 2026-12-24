/** Builds an element. Text is always inserted as text, never as markup. */
export function el(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(props)) {
    if (key === "style") node.style.cssText = value;
    else node[key] = value;
  }
  node.append(...children.filter((child) => child !== null));
  return node;
}

export const text = (tag, className, textContent) => el(tag, { className, textContent });

const toast = document.getElementById("toast");
/** Prints a message to the terminal the app was started from. */
export const log = (message) => window.__TAURI__.core.invoke("log", { message });

let timer;
export function showError(error) {
  const message = String(error);
  log(`error: ${message}`);
  toast.textContent = message[0].toUpperCase() + message.slice(1);
  // An open dialog covers the page, so the message goes inside it.
  (document.querySelector("dialog[open]") ?? document.body).append(toast);
  toast.hidden = false;
  clearTimeout(timer);
  timer = setTimeout(() => (toast.hidden = true), 5000);
}
