/**
 * The binary messages of the live pictures, one per picture or change of
 * state. Little endian: kind (1 byte), profile id (16), page width (2), page
 * height (2), age in milliseconds (4), live (1), length of the host (2), the
 * host, then the JPEG. `live_view/message.rs` writes the same layout.
 */
const HEADER = 28;

export type LiveMessageKind = "picture" | "state" | "gone";
const KINDS: Record<number, LiveMessageKind> = {
  1: "picture",
  2: "state",
  3: "gone",
};

export interface LiveMessage {
  kind: LiveMessageKind;
  profileId: string;
  /** The page's viewport in CSS pixels. */
  width: number;
  height: number;
  /** How old the picture was when it was sent. */
  ageMs: number;
  /** False while the picture rests: the window is out of the person's sight. */
  live: boolean;
  /** The site in view, empty for a blank or internal page. */
  host: string;
  jpeg: Uint8Array<ArrayBuffer>;
}

function uuidAt(bytes: Uint8Array, at: number): string {
  let hex = "";
  for (let i = at; i < at + 16; i++) {
    hex += (bytes[i] ?? 0).toString(16).padStart(2, "0");
  }
  return [
    hex.slice(0, 8),
    hex.slice(8, 12),
    hex.slice(12, 16),
    hex.slice(16, 20),
    hex.slice(20),
  ].join("-");
}

/** Null for a message this build does not know. */
export function readLiveMessage(buffer: ArrayBuffer): LiveMessage | null {
  if (buffer.byteLength < HEADER) return null;
  const view = new DataView(buffer);
  const bytes = new Uint8Array(buffer);
  const kind = KINDS[view.getUint8(0)];
  const hostEnd = HEADER + view.getUint16(26, true);
  if (!kind || hostEnd > buffer.byteLength) return null;
  return {
    kind,
    profileId: uuidAt(bytes, 1),
    width: view.getUint16(17, true),
    height: view.getUint16(19, true),
    ageMs: view.getUint32(21, true),
    live: view.getUint8(25) === 1,
    host: new TextDecoder().decode(bytes.subarray(HEADER, hostEnd)),
    jpeg: bytes.subarray(hostEnd),
  };
}

/** The same message as bytes, for demos and tests that stand in for the backend. */
export function writeLiveMessage(message: LiveMessage): ArrayBuffer {
  const host = new TextEncoder().encode(message.host);
  const buffer = new ArrayBuffer(HEADER + host.length + message.jpeg.length);
  const view = new DataView(buffer);
  const bytes = new Uint8Array(buffer);
  const kind = Object.entries(KINDS).find(([, name]) => name === message.kind);
  view.setUint8(0, Number(kind?.[0]));
  const id = message.profileId.replaceAll("-", "");
  for (let i = 0; i < 16; i++) {
    bytes[1 + i] = Number.parseInt(id.slice(i * 2, i * 2 + 2), 16);
  }
  view.setUint16(17, message.width, true);
  view.setUint16(19, message.height, true);
  view.setUint32(21, message.ageMs, true);
  view.setUint8(25, message.live ? 1 : 0);
  view.setUint16(26, host.length, true);
  bytes.set(host, HEADER);
  bytes.set(message.jpeg, HEADER + host.length);
  return buffer;
}
