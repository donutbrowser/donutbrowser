/** One eye of the whole list moves at a time, about this often. */
const TURN_MS = 2_500;
const BLINK_MS = 260;
const LOOK_MS = 900;
/** Every third turn or so is a glance aside, not a blink. */
const LOOKS = 0.3;

const eyes = new Set<SVGElement>();
let timer = 0;

function turn(): void {
  if (
    document.visibilityState !== "visible" ||
    window.matchMedia("(prefers-reduced-motion: reduce)").matches
  ) {
    return;
  }
  // A lone eye rests half of the turns.
  if (eyes.size === 1 && Math.random() < 0.5) return;
  const eye = [...eyes][Math.floor(Math.random() * eyes.size)];
  const looks = Math.random() < LOOKS;
  eye.dataset.eye = looks ? "looks" : "blinks";
  window.setTimeout(
    () => {
      delete eye.dataset.eye;
    },
    looks ? LOOK_MS : BLINK_MS,
  );
}

/**
 * Lets an eye blink now and then. An endless animation on each eye would keep
 * the window drawing all day, so they take turns: nothing is drawn between.
 */
export function livenEye(eye: SVGElement): () => void {
  eyes.add(eye);
  if (timer === 0) timer = window.setInterval(turn, TURN_MS);
  return () => {
    eyes.delete(eye);
    if (eyes.size === 0) {
      window.clearInterval(timer);
      timer = 0;
    }
  };
}
