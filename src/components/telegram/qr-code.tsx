/** Clear space around the code, in modules, which a scanner needs. */
const QUIET = 4;

/** A QR code, dark on light in every theme: many scanners need that. */
export function QrCode({
  qr,
  label,
}: {
  qr: { size: number; path: string };
  label: string;
}) {
  const side = qr.size + 2 * QUIET;
  return (
    <svg
      role="img"
      aria-label={label}
      data-slot="telegram-qr"
      viewBox={`${-QUIET} ${-QUIET} ${side} ${side}`}
      shapeRendering="crispEdges"
      className="size-44 shrink-0 rounded-xl"
    >
      <rect x={-QUIET} y={-QUIET} width={side} height={side} fill="#fff" />
      <path d={qr.path} fill="#000" />
    </svg>
  );
}
