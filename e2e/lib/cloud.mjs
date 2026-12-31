import { randomUUID } from "node:crypto";
import http from "node:http";

const RESERVED_MS = 60_000;

/** An unsigned token: the app reads only its expiry. */
function token(sub) {
  const part = (value) =>
    Buffer.from(JSON.stringify(value)).toString("base64url");
  const exp = Math.floor(Date.now() / 1000) + 3600;
  return `${part({ alg: "none" })}.${part({ sub, exp })}.e2e`;
}

function cloudUser(name, role, rules) {
  return {
    id: `user-${name}`,
    email: `${name}@example.com`,
    plan: "team",
    planPeriod: "monthly",
    subscriptionStatus: "active",
    profileLimit: 100,
    cloudProfilesUsed: 0,
    proxyBandwidthLimitMb: 0,
    proxyBandwidthUsedMb: 0,
    teamId: "team-1",
    teamName: "E2E team",
    teamRole: role,
    ...(rules && { teamRules: rules }),
    effectivePlan: "team",
    deviceOrdinal: 1,
    deviceCount: 1,
    isPrimaryDevice: true,
    entitlements: {
      active: true,
      browserAutomation: true,
      cloudBackup: true,
      teamCollaboration: true,
      profileLimit: 100,
    },
  };
}

/**
 * Stands in for Donut cloud and its sync server: sign-in (the code is the
 * member's name), and the live profile locks and asks of one team. Uploads
 * wait until `finishUploads()`, then fail, which ends them too. Everyone is a
 * member, but for the roles in `roles`, by name. `credits` maps a path of
 * the credit routes to its answer, or to a function of the method and the body
 * that gives the status and the answer; without it the cloud has no such routes.
 * `extra` answers further routes and says whether it did, `upgrade` takes a
 * WebSocket, and `entitlements` add to those of each member.
 */
export async function teamCloud({
  roles = {},
  credits = null,
  entitlements = {},
  extra = null,
  upgrade = null,
} = {}) {
  const roleOf = (name) => roles[name] ?? "member";
  const rules = new Map();
  const userOf = (name) => {
    const user = cloudUser(name, roleOf(name), rules.get(name));
    return {
      ...user,
      entitlements: { ...user.entitlements, ...entitlements },
    };
  };
  const locks = new Map();
  const requests = new Map();
  const streams = new Set();
  const calls = [];
  let uploads = [];
  let holdUploads = true;
  const now = () => new Date().toISOString();

  const lockView = (lock, user) => ({
    ...lock,
    canRequest: lock.lockedBy !== user && lock.state === "running",
  });
  const requestView = ({ asker, holder, ...request }, user) =>
    user === asker || user === holder
      ? { ...request, role: user === asker ? "asker" : "holder" }
      : null;
  const send = (stream, frame) => {
    stream.response.write(
      `event: ${frame.type}\nid: 1\ndata: ${JSON.stringify({ at: now(), ...frame })}\n\n`,
    );
  };
  const sayLock = (lock) => {
    for (const stream of streams)
      send(stream, { type: "lock", lock: lockView(lock, stream.user) });
  };
  const sayRequest = (request) => {
    for (const stream of streams) {
      const view = requestView(request, stream.user);
      if (view) send(stream, { type: "request", request: view });
    }
  };
  const release = (profileId) => {
    if (!locks.delete(profileId)) return false;
    for (const stream of streams) send(stream, { type: "released", profileId });
    for (const request of requests.values()) {
      if (request.profileId !== profileId) continue;
      if (request.status === "granted") {
        request.status = "ready";
        request.reservedUntil = new Date(
          Date.now() + RESERVED_MS,
        ).toISOString();
      } else if (request.status === "open") {
        request.status = "ended";
        request.reason = "released";
      } else continue;
      sayRequest(request);
    }
    return true;
  };

  const lockRoute = (request, response, user, parts, body, reply) => {
    const [profileId, action, requestId, answer] = parts;
    const email = `${user.slice("user-".length)}@example.com`;
    const lock = locks.get(profileId);
    if (request.method === "GET" && profileId === "events") {
      response.writeHead(200, { "content-type": "text/event-stream" });
      const stream = { user, response };
      streams.add(stream);
      response.on("close", () => streams.delete(stream));
      send(stream, {
        type: "state",
        locks: [...locks.values()].map((item) => lockView(item, user)),
        requests: [...requests.values()]
          .filter((item) => ["open", "granted", "ready"].includes(item.status))
          .map((item) => requestView(item, user))
          .filter(Boolean),
      });
      return;
    }
    if (request.method === "GET" && !profileId) {
      reply(
        200,
        [...locks.values()].map((item) => lockView(item, user)),
      );
      return;
    }
    if (request.method === "POST" && !action) {
      const reserved = [...requests.values()].find(
        (item) => item.profileId === profileId && item.status === "ready",
      );
      if (lock && lock.lockedBy !== user) {
        reply(201, {
          success: false,
          lockedBy: lock.lockedBy,
          lockedByEmail: lock.lockedByEmail,
          lockedAt: lock.lockedAt,
          ...(lock.state === "saving"
            ? { code: "PROFILE_SAVING" }
            : { canRequest: true }),
        });
        return;
      }
      if (reserved && reserved.asker !== user) {
        reply(201, {
          success: false,
          lockedBy: reserved.asker,
          lockedByEmail: reserved.requesterEmail,
          code: "PROFILE_RESERVED",
        });
        return;
      }
      const taken = {
        profileId,
        lockedBy: user,
        lockedByEmail: email,
        lockedAt: now(),
        expiresAt: new Date(Date.now() + 300_000).toISOString(),
        state: "running",
      };
      locks.set(profileId, taken);
      sayLock(taken);
      if (reserved) {
        reserved.status = "ended";
        reserved.reason = "taken";
        sayRequest(reserved);
      }
      reply(201, { success: true });
      return;
    }
    if (request.method === "DELETE" && !action) {
      reply(200, {
        released: lock?.lockedBy === user && release(profileId),
      });
      return;
    }
    if (action === "heartbeat") {
      const mine = lock?.lockedBy === user;
      if (mine && body?.state && body.state !== lock.state) {
        lock.state = body.state;
        sayLock(lock);
      }
      reply(201, { refreshed: mine });
      return;
    }
    if (action === "requests" && !requestId) {
      if (!lock) {
        reply(409, { code: "PROFILE_NOT_LOCKED" });
        return;
      }
      const asked = {
        id: randomUUID(),
        profileId,
        asker: user,
        holder: lock.lockedBy,
        status: "open",
        reason: null,
        holderEmail: lock.lockedByEmail,
        requesterEmail: email,
        createdAt: now(),
        expiresAt: new Date(Date.now() + 600_000).toISOString(),
        reservedUntil: null,
      };
      requests.set(asked.id, asked);
      sayRequest(asked);
      reply(201, requestView(asked, user));
      return;
    }
    const asked = requests.get(requestId);
    if (!asked) {
      reply(404, { code: "PROFILE_REQUEST_NOT_FOUND" });
      return;
    }
    if (request.method === "DELETE") {
      asked.status = "ended";
      asked.reason = "cancelled";
    } else {
      asked.status = answer === "grant" ? "granted" : "declined";
    }
    sayRequest(asked);
    reply(200, requestView(asked, user));
  };

  const memberView = (name) => ({
    userId: `user-${name}`,
    email: `${name}@example.com`,
    role: roleOf(name),
    status: "active",
    groupAccess: null,
    ...(rules.has(name) && { rules: rules.get(name) }),
  });
  const memberRoute = (request, [userId, what], body, reply) => {
    if (request.method === "GET") {
      reply(200, Object.keys(roles).map(memberView));
      return;
    }
    const name = userId.slice("user-".length);
    if (what === "rules") {
      if (body.rules?.length) rules.set(name, body.rules);
      else rules.delete(name);
      for (const stream of streams)
        if (stream.user === userId) send(stream, { type: "access" });
    }
    reply(200, memberView(name));
  };

  const server = http.createServer((request, response) => {
    let text = "";
    request.setEncoding("utf8");
    request.on("data", (chunk) => {
      text += chunk;
    });
    request.on("end", () => {
      const url = new URL(request.url, "http://cloud");
      const reply = (status, value) => {
        response.writeHead(status, { "content-type": "application/json" });
        response.end(value === null ? undefined : JSON.stringify(value));
      };
      let body = null;
      try {
        body = text ? JSON.parse(text) : null;
      } catch {
        // Not JSON: no route here reads it.
      }
      let user = null;
      try {
        const claims = request.headers.authorization?.split(".")[1];
        user = JSON.parse(Buffer.from(claims, "base64url").toString()).sub;
      } catch {
        // Signed out.
      }
      calls.push({ method: request.method, path: url.pathname, user, body });
      const name = (user ?? "").slice("user-".length);
      const answers = new Map(Object.entries(credits ?? {}));
      const route = url.pathname + url.search;
      if (url.pathname.startsWith("/sync/")) {
        // An upload in progress: it ends when the test says so.
        const fail = () => reply(400, { message: "E2E sync server" });
        if (url.pathname.startsWith("/sync/v1/locks/")) reply(404, {});
        // Nothing is stored here, so the mark of an old delete is gone.
        else if (url.pathname === "/sync/v1/objects/delete")
          reply(200, { deleted: false, tombstoneCreated: false });
        else if (holdUploads) uploads.push(fail);
        else fail();
      } else if (url.pathname === "/api/auth/device-code/challenge") {
        reply(201, { challengeId: "c", prefix: "e2e", difficulty: 1 });
      } else if (url.pathname === "/api/auth/device-code/exchange") {
        reply(201, {
          accessToken: token(`user-${body.code}`),
          refreshToken: `refresh-${body.code}`,
          user: userOf(body.code),
        });
      } else if (url.pathname === "/api/auth/me") {
        reply(200, userOf(name));
      } else if (url.pathname === "/api/auth/sync-token") {
        reply(201, { syncToken: token(user) });
      } else if (user && url.pathname.startsWith("/api/profile-locks")) {
        lockRoute(
          request,
          response,
          user,
          url.pathname.split("/").slice(3),
          body,
          reply,
        );
      } else if (user && extra?.(request, url, body, reply)) {
        // Answered.
      } else if (user && answers.has(route)) {
        const answer = answers.get(route);
        if (typeof answer === "function")
          reply(...answer(request.method, body));
        else reply(200, answer);
      } else if (answers.has(route)) {
        // As the cloud does: the route is there, and wants an account.
        reply(401, { message: "Unauthorized" });
      } else if (url.pathname.startsWith("/api/teams/team-1/members")) {
        memberRoute(request, url.pathname.split("/").slice(5), body, reply);
      } else {
        reply(404, { message: "Not in this stand-in" });
      }
    });
  });
  const upgraded = new Set();
  server.on("upgrade", (request, socket) => {
    upgraded.add(socket);
    if (upgrade) upgrade(request, socket);
    else socket.destroy();
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const url = `http://127.0.0.1:${server.address().port}`;
  return {
    calls,
    env: {
      DONUT_E2E_CLOUD_API_URL: url,
      DONUT_E2E_CLOUD_SYNC_URL: `${url}/sync`,
    },
    lockOf: (profileId) => locks.get(profileId) ?? null,
    finishUploads() {
      holdUploads = false;
      for (const fail of uploads.splice(0)) fail();
      uploads = [];
    },
    holdUploads() {
      holdUploads = true;
    },
    close: () =>
      new Promise((resolve) => {
        server.close(resolve);
        server.closeAllConnections();
        for (const socket of upgraded) socket.destroy();
      }),
  };
}
