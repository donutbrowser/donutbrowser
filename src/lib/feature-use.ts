import type { NotedFeature } from "@/lib/tips";

let listener: ((feature: NotedFeature) => void) | null = null;

/** Tells the tips that the person used a feature that leaves no trace. */
export function featureUsed(feature: NotedFeature): void {
  listener?.(feature);
}

/** The tips listen while the app is open. Returns the end of it. */
export function onFeatureUsed(
  next: (feature: NotedFeature) => void,
): () => void {
  listener = next;
  return () => {
    if (listener === next) listener = null;
  };
}
