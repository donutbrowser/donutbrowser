export type Rgb = readonly [number, number, number];

/** The background and the text of the page. */
export interface StackColors {
  paper: Rgb;
  ink: Rgb;
}

/** Any CSS color as the screen shows it, from 0 to 1. */
function rgbOf(color: string, pen: CanvasRenderingContext2D): Rgb {
  pen.clearRect(0, 0, 1, 1);
  pen.fillStyle = color;
  pen.fillRect(0, 0, 1, 1);
  const [r, g, b] = pen.getImageData(0, 0, 1, 1).data;
  return [r / 255, g / 255, b / 255];
}

/** The two tokens of the theme from which the picture takes all its tones. */
export function readStackColors(element: Element): StackColors {
  const style = getComputedStyle(element);
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 1;
  const pen = canvas.getContext("2d", { willReadFrequently: true });
  if (!pen) return { paper: [0, 0, 0], ink: [1, 1, 1] };
  return {
    paper: rgbOf(style.getPropertyValue("--background"), pen),
    ink: rgbOf(style.getPropertyValue("--foreground"), pen),
  };
}

/** Calls back when the theme changes. It is on the root, as classes and as styles. */
export function onThemeChange(changed: () => void): () => void {
  const observer = new MutationObserver(changed);
  observer.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ["class", "style"],
  });
  return () => {
    observer.disconnect();
  };
}
