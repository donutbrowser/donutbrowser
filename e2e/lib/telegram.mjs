import http from "node:http";

export const BOT_TOKEN = "123456:ABC-DEF1234ghIkl-zyx57W2v1u123ew11";
const BOT = {
  id: 123456,
  is_bot: true,
  first_name: "My Donut agent",
  username: "ann_donut_agent_bot",
};
const HOLD_MS = 500;

/**
 * Stands in for the Telegram Bot API and for the phones that talk to the
 * bot. `chat` is what the paired person sees, as Telegram has it now.
 */
export async function telegramServer() {
  let updates = [];
  let nextUpdate = 1;
  let nextMessage = 1;
  let chat = [];
  const notes = [];
  const scripted = [];
  const waiting = new Set();
  const state = { webhook: "", token: BOT_TOKEN, shared: false };

  const wake = () => {
    for (const go of waiting) go();
    waiting.clear();
  };
  const message = (body) => ({
    message_id: nextMessage++,
    from: BOT,
    chat: { id: body.chat_id, type: "private" },
    date: Math.floor(Date.now() / 1000),
    text: body.text,
    reply_markup: body.reply_markup,
  });
  const push = (update) => {
    updates.push({ update_id: nextUpdate++, ...update });
    wake();
  };

  async function answer(method, body) {
    const index = scripted.findIndex((item) => item.method === method);
    if (index >= 0) {
      const [{ status, parameters }] = scripted.splice(index, 1);
      return { status, parameters };
    }
    switch (method) {
      case "getMe":
        return { result: BOT };
      case "getWebhookInfo":
        return { result: { url: state.webhook } };
      case "deleteWebhook":
        state.webhook = "";
        return { result: true };
      case "getUpdates": {
        if (state.shared || state.webhook) return { status: 409 };
        updates = updates.filter((u) => u.update_id >= (body.offset ?? 0));
        if (updates.length === 0 && body.timeout > 0) {
          await new Promise((resolve) => {
            waiting.add(resolve);
            setTimeout(resolve, HOLD_MS);
          });
          if (state.shared) return { status: 409 };
        }
        return { result: updates };
      }
      case "sendMessage": {
        const sent = message(body);
        chat.push(sent);
        return { result: sent };
      }
      case "editMessageText": {
        const known = chat.find((m) => m.message_id === body.message_id);
        if (!known) return { status: 400 };
        known.text = body.text;
        known.reply_markup = body.reply_markup;
        return { result: known };
      }
      case "deleteMessage":
        chat = chat.filter((m) => m.message_id !== body.message_id);
        return { result: true };
      case "answerCallbackQuery":
        notes.push(body.text ?? "");
        return { result: true };
      default:
        return { result: true };
    }
  }

  const server = http.createServer((request, response) => {
    let text = "";
    request.setEncoding("utf8");
    request.on("data", (chunk) => {
      text += chunk;
    });
    request.on("end", async () => {
      const [, token, method] =
        request.url.match(/^\/bot([^/]+)\/(\w+)$/) ?? [];
      const known = token === state.token;
      const {
        status = 200,
        result,
        parameters,
      } = known
        ? await answer(method, text ? JSON.parse(text) : {})
        : { status: 401 };
      response.writeHead(status, { "content-type": "application/json" });
      response.end(
        JSON.stringify(
          status === 200
            ? { ok: true, result }
            : { ok: false, error_code: status, description: "no", parameters },
        ),
      );
    });
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));

  const user = (id) => ({ id, is_bot: false, first_name: "Ann" });
  return {
    env: {
      DONUT_E2E_TELEGRAM_URL: `http://127.0.0.1:${server.address().port}`,
    },
    state,
    notes,
    /** The next call of `method` is refused with `status`. */
    refuse(method, status, parameters) {
      scripted.push({ method, status, parameters });
    },
    messages: () => structuredClone(chat),
    find: (words) =>
      structuredClone(chat.findLast((m) => m.text.includes(words)) ?? null),
    write(from, text, replyTo) {
      push({
        message: {
          message_id: nextMessage++,
          from: user(from),
          chat: { id: from, type: "private" },
          date: Math.floor(Date.now() / 1000),
          text,
          ...(replyTo ? { reply_to_message: replyTo } : {}),
        },
      });
    },
    /** Press the button labelled `label` on `message`, or send `data`. */
    press(from, on, label, data) {
      const button = on.reply_markup.inline_keyboard
        .flat()
        .find((item) => item.text.includes(label));
      if (!button) throw new Error(`No button ${label} on "${on.text}"`);
      push({
        callback_query: {
          id: `press-${nextUpdate}`,
          from: user(from),
          message: on,
          data: data ?? button.callback_data,
        },
      });
    },
    close: () =>
      new Promise((resolve) => {
        wake();
        server.closeAllConnections();
        server.close(resolve);
      }),
  };
}
