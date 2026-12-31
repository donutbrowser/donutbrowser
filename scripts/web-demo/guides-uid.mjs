/** An id for a profile of a picture. The live pictures need a real one. */
export const uid = (kind, n) =>
  `${kind.repeat(8)}-0000-4000-8000-${String(n).padStart(12, "0")}`;
