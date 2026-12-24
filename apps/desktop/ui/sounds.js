// Short synthesized sounds for game events: [frequency in Hz, start, duration in seconds].
const SOUNDS = {
  round_started: [[392, 0, 0.15], [523, 0.15, 0.15], [659, 0.3, 0.35]],
  buttons_opened: [[880, 0, 0.12]],
  buzzed: [[587, 0, 0.1], [784, 0.1, 0.2]],
  false_start: [[196, 0, 0.2]],
  time_up: [[330, 0, 0.18], [262, 0.2, 0.35]],
  correct: [[659, 0, 0.12], [880, 0.12, 0.3]],
  wrong: [[247, 0, 0.18], [185, 0.18, 0.35]],
  game_over: [[523, 0, 0.18], [659, 0.18, 0.18], [784, 0.36, 0.18], [1047, 0.54, 0.6]],
};

let context;

export function playSound(event) {
  const name = event.type === "judged" ? (event.correct ? "correct" : "wrong") : event.type;
  const notes = SOUNDS[name];
  if (!notes) return;
  context ??= new AudioContext();
  context.resume();
  for (const [frequency, start, duration] of notes) {
    const oscillator = context.createOscillator();
    const volume = context.createGain();
    const from = context.currentTime + start;
    oscillator.type = "triangle";
    oscillator.frequency.value = frequency;
    volume.gain.setValueAtTime(0.25, from);
    volume.gain.exponentialRampToValueAtTime(0.001, from + duration);
    oscillator.connect(volume).connect(context.destination);
    oscillator.start(from);
    oscillator.stop(from + duration);
  }
}
