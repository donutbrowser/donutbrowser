/**
 * The demo rests while nobody sees it: no frame, no timer and no animation of
 * the app runs until the page around it brings it back.
 */
let resting = false;
const held: (() => void)[] = [];

/** Runs `run` now, or when the rest is over. */
function hold(run: () => void): void {
  if (resting) held.push(run);
  else run();
}

/** Call it before the app starts: it takes the timers that it finds. */
export function installRest(): void {
  const { requestAnimationFrame: frame, setTimeout: later } = window;
  const { setInterval: every, cancelAnimationFrame: cancel } = window;
  const stopped = new Set<number>();
  window.requestAnimationFrame = (run) => {
    const id = frame((at) => {
      hold(() => {
        if (!stopped.delete(id)) run(at);
      });
    });
    return id;
  };
  window.cancelAnimationFrame = (id) => {
    if (resting) stopped.add(id);
    cancel(id);
  };
  const { clearTimeout: clear } = window;
  const cleared = new Set<number>();
  window.setTimeout = ((run: TimerHandler, ms?: number, ...rest: unknown[]) => {
    const id = later(() => {
      hold(() => {
        if (!cleared.delete(id) && typeof run === "function") run(...rest);
      });
    }, ms);
    return id;
  }) as typeof window.setTimeout;
  window.clearTimeout = (id) => {
    if (resting && typeof id === "number") cleared.add(id);
    clear(id);
  };
  window.setInterval = ((run: TimerHandler, ms?: number, ...rest: unknown[]) =>
    every(() => {
      if (!resting && typeof run === "function") run(...rest);
    }, ms)) as typeof window.setInterval;
}

let paused: Animation[] = [];
export function rest(on: boolean): void {
  if (on === resting) return;
  resting = on;
  if (on) {
    paused = document
      .getAnimations()
      .filter((one) => one.playState === "running");
    for (const one of paused) one.pause();
    return;
  }
  for (const one of paused) one.play();
  paused = [];
  for (const run of held.splice(0)) run();
}
