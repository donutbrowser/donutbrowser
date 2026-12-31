import { createHash } from "node:crypto";

const MAGIC = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/**
 * The server side of one WebSocket, for a stand-in: text frames both ways and
 * a close. `onText` gets each message, `onClose` the end.
 */
export function acceptWebSocket(request, socket, { onText, onClose }) {
  const key = request.headers["sec-websocket-key"];
  const accept = createHash("sha1")
    .update(key + MAGIC)
    .digest("base64");
  socket.write(
    `HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`,
  );
  let buffer = Buffer.alloc(0);
  let message = [];
  const frame = (opcode, payload) => {
    const { length } = payload;
    const head =
      length < 126
        ? Buffer.from([0x80 | opcode, length])
        : length < 65_536
          ? Buffer.from([0x80 | opcode, 126, length >> 8, length & 255])
          : Buffer.concat([
              Buffer.from([0x80 | opcode, 127]),
              (() => {
                const size = Buffer.alloc(8);
                size.writeBigUInt64BE(BigInt(length));
                return size;
              })(),
            ]);
    if (!socket.destroyed) socket.write(Buffer.concat([head, payload]));
  };
  const read = () => {
    if (buffer.length < 2) return false;
    const last = (buffer[0] & 0x80) !== 0;
    const opcode = buffer[0] & 0x0f;
    let length = buffer[1] & 0x7f;
    let at = 2;
    if (length === 126) {
      if (buffer.length < 4) return false;
      length = buffer.readUInt16BE(2);
      at = 4;
    } else if (length === 127) {
      if (buffer.length < 10) return false;
      length = Number(buffer.readBigUInt64BE(2));
      at = 10;
    }
    // A client always masks what it sends.
    if (buffer.length < at + 4 + length) return false;
    const mask = buffer.subarray(at, at + 4);
    const payload = Buffer.from(buffer.subarray(at + 4, at + 4 + length));
    for (let i = 0; i < length; i += 1) payload[i] ^= mask[i & 3];
    buffer = buffer.subarray(at + 4 + length);
    if (opcode === 8) socket.end();
    else if (opcode === 9) frame(10, payload);
    else if (opcode <= 2) {
      message.push(payload);
      if (last) {
        const text = Buffer.concat(message).toString("utf8");
        message = [];
        onText(text);
      }
    }
    return true;
  };
  socket.on("data", (chunk) => {
    buffer = Buffer.concat([buffer, chunk]);
    while (read());
  });
  socket.on("error", () => socket.destroy());
  socket.on("close", () => onClose());
  return {
    send: (value) => frame(1, Buffer.from(JSON.stringify(value))),
    close: () => socket.destroy(),
  };
}
