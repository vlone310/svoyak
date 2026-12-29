const SYNC_EVERY = 1000;
const SYNC_KEEP = 20;
const SILENCE_LIMIT = 3500;

export const $ = (id) => document.getElementById(id);

/** Connection to the room: syncs clocks and restores itself after a drop. */
export class Connection {
  #socket = null;
  #samples = [];
  #heard = 0;
  #retry = 0;
  #timer = 0;
  #stopped = false;

  constructor({ hello, onMessage, onStatus }) {
    this.hello = hello;
    this.onMessage = onMessage;
    this.onStatus = onStatus;
    this.#open();
    setInterval(() => this.#tick(), SYNC_EVERY);
    document.addEventListener("visibilitychange", () => {
      if (document.hidden || this.#stopped) return;
      // The page's clock may have stopped during sleep, old samples are wrong.
      this.#samples = [];
      if (this.#socket?.readyState === WebSocket.OPEN) this.#heard = performance.now(), this.#burst();
      else this.#reopen(0);
    });
    addEventListener("online", () => this.#stopped || this.#reopen(0));
  }

  get online() {
    return this.#socket?.readyState === WebSocket.OPEN;
  }

  send(message) {
    if (this.online) this.#socket.send(JSON.stringify(message));
  }

  /** Server time for a performance.now() mark; null until the clocks are synced. */
  toServer(local = performance.now()) {
    const offset = this.#offset();
    return offset === null ? null : local + offset;
  }

  /** Milliseconds left until a moment on the server's clock. */
  until(serverTime) {
    return serverTime - (this.toServer() ?? serverTime);
  }

  stop() {
    this.#stopped = true;
    clearTimeout(this.#timer);
    this.#socket?.close();
  }

  // The fastest exchange is the least distorted by the network.
  #offset() {
    if (!this.#samples.length) return null;
    return this.#samples.reduce((a, b) => (b.rtt < a.rtt ? b : a)).offset;
  }

  #open() {
    const page = location.pathname.replace(/\/host\/?$/, "").replace(/\/$/, "");
    const scheme = location.protocol === "https:" ? "wss" : "ws";
    const socket = new WebSocket(`${scheme}://${location.host}${page}/ws`);
    this.#socket = socket;
    this.#heard = performance.now();
    socket.onopen = () => {
      if (socket !== this.#socket) return;
      this.#samples = [];
      const hello = this.hello();
      if (hello) this.send(hello);
      this.#burst();
    };
    socket.onmessage = ({ data }) => {
      if (socket !== this.#socket) return;
      const now = performance.now();
      this.#heard = now;
      const message = JSON.parse(data);
      if (message.type === "sync") {
        this.#samples.push({ rtt: now - message.t0, offset: message.server - (message.t0 + now) / 2 });
        if (this.#samples.length > SYNC_KEEP) this.#samples.shift();
        if (this.#retry || this.#samples.length === 1) this.onStatus(true);
        this.#retry = 0;
        return;
      }
      if (message.type === "bye") this.stop();
      this.onMessage(message);
    };
    socket.onclose = () => {
      if (socket !== this.#socket || this.#stopped) return;
      this.onStatus(false);
      this.#reopen(Math.min(250 * 2 ** this.#retry++, 3000));
    };
  }

  #reopen(delay) {
    clearTimeout(this.#timer);
    this.#timer = setTimeout(() => {
      const old = this.#socket;
      this.#open();
      old?.close();
    }, delay);
  }

  #sync() {
    this.send({ type: "sync", t0: performance.now() });
  }

  #burst() {
    for (let i = 0; i < 6; i++) setTimeout(() => this.#sync(), i * 80);
  }

  #tick() {
    if (this.#stopped) return;
    // Wi-Fi may vanish silently: the socket looks open but nothing comes back.
    if (this.#socket.readyState <= WebSocket.OPEN && performance.now() - this.#heard > SILENCE_LIMIT) {
      this.onStatus(false);
      this.#reopen(0);
      return;
    }
    this.#sync();
  }
}

export function element(tag, className = "", text = "") {
  const node = document.createElement(tag);
  node.className = className;
  node.textContent = text;
  return node;
}

/** The same colours as on the board; gold, green and red have meanings. */
const COLORS = ["#ff8a5c", "#57c8ff", "#ff86d0", "#b4ec51", "#b9a2ff", "#40e0c8", "#ffb347", "#8fb4ff", "#e8d3b0", "#e58bff"];
export const colorOf = (id) => COLORS[id % COLORS.length];
export const initial = (name) => [...name][0]?.toUpperCase() ?? "";

/**
 * Draws the buttons and the input field sent by the app. The DOM is rebuilt only
 * when the content changes, so half-typed text and taps in progress survive updates.
 */
export class Panel {
  #drawn = "";
  #draftTimer = 0;
  #revision = 0;

  constructor(root, { onAction, onDraft }) {
    this.root = root;
    this.onAction = onAction;
    this.onDraft = onDraft;
  }

  draw({ title = "", note = "", sections = [], input = null }, revision) {
    this.#revision = revision;
    const content = JSON.stringify([title, note, sections, input]);
    if (content === this.#drawn) return;
    this.#drawn = content;
    clearTimeout(this.#draftTimer);
    const nodes = [];
    if (title) nodes.push(element("h2", "", title));
    if (note) nodes.push(element("p", "note", note));
    for (const section of sections) {
      if (section.title) nodes.push(element("h3", "", section.title));
      nodes.push(this.buttons(section.actions));
    }
    if (input) nodes.push(this.#form(input));
    this.root.classList.toggle("message", !sections.length && !input);
    this.root.replaceChildren(...nodes);
    this.root.scrollTop = 0;
  }

  buttons(actions) {
    const group = element("div", "actions");
    if (actions.every((a) => a.label.length <= 6)) group.classList.add("short");
    group.append(
      ...actions.map(({ id, label, style, confirm: question }) => {
        const button = element("button", `action ${style}`, label);
        button.type = "button";
        button.addEventListener("click", () => {
          if (!question || confirm(question)) this.#act(id, null);
        });
        return button;
      }),
    );
    return group;
  }

  #act(id, value) {
    clearTimeout(this.#draftTimer);
    this.onAction({ id, value, revision: this.#revision });
  }

  #form({ id, label, submit, kind }) {
    const form = element("form", "entry");
    const caption = element("label", "", label);
    const field = element("input");
    field.required = true;
    field.autocomplete = "off";
    field.enterKeyHint = "send";
    if (kind.type === "number") {
      field.type = "number";
      field.inputMode = "numeric";
      Object.assign(field, { min: kind.min, max: kind.max, step: kind.step });
    } else {
      field.maxLength = kind.max_chars;
      const draft = () => this.onDraft?.({ id, value: field.value, revision: this.#revision });
      field.addEventListener("input", () => {
        clearTimeout(this.#draftTimer);
        this.#draftTimer = setTimeout(draft, 150);
      });
    }
    caption.append(field);
    form.append(caption, element("button", "action primary", submit));
    form.addEventListener("submit", (event) => {
      event.preventDefault();
      this.#act(id, field.value.trim());
    });
    return form;
  }
}
