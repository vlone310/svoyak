const SYNC_EVERY = 1000;
const SYNC_KEEP = 20;
const SILENCE_LIMIT = 3500;

export const $ = (id) => document.getElementById(id);

/** Соединение с комнатой: сверяет часы и само восстанавливается после обрыва. */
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
      // Во сне часы страницы могли остановиться, старые замеры неверны.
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

  /** Время сервера для отметки performance.now(); null, пока часы не сверены. */
  toServer(local = performance.now()) {
    const offset = this.#offset();
    return offset === null ? null : local + offset;
  }

  /** Сколько миллисекунд осталось до момента по часам сервера. */
  until(serverTime) {
    return serverTime - (this.toServer() ?? serverTime);
  }

  stop() {
    this.#stopped = true;
    clearTimeout(this.#timer);
    this.#socket?.close();
  }

  // Самый быстрый обмен меньше всего искажён сетью.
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
    // Wi-Fi мог пропасть молча: сокет считает себя открытым, но ответов нет.
    if (this.#socket.readyState <= WebSocket.OPEN && performance.now() - this.#heard > SILENCE_LIMIT) {
      this.onStatus(false);
      this.#reopen(0);
      return;
    }
    this.#sync();
  }
}
