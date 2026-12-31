import assert from "node:assert/strict";
import test from "node:test";
import {
  firstHopChoices,
  firstHopUsers,
  proxiesBefore,
} from "./proxy-chain.ts";

const proxy = (id, via_proxy_id = null) => ({
  id,
  name: `${id} name`,
  via_proxy_id,
});
const CHAIN = [proxy("a"), proxy("b", "a"), proxy("c", "b"), proxy("other")];
const ids = (proxies) => proxies.map(({ id }) => id);

test("the way to a proxy starts with the nearest one", () => {
  assert.deepEqual(ids(proxiesBefore(CHAIN, CHAIN[2])), ["b", "a"]);
  assert.deepEqual(proxiesBefore(CHAIN, CHAIN[0]), []);
});

test("a circle and a missing proxy end the way", () => {
  const circle = [proxy("a", "b"), proxy("b", "a")];
  assert.deepEqual(ids(proxiesBefore(circle, circle[0])), ["b"]);
  assert.deepEqual(proxiesBefore(CHAIN, proxy("new", "gone")), []);
});

test("a proxy is never offered itself or a proxy behind it", () => {
  assert.deepEqual(ids(firstHopChoices(CHAIN, ["a"])), ["other"]);
  assert.deepEqual(ids(firstHopChoices(CHAIN, ["c"])), ["a", "b", "other"]);
  assert.deepEqual(ids(firstHopChoices(CHAIN, [])), ids(CHAIN));
  assert.deepEqual(ids(firstHopChoices(CHAIN, ["b", "other"])), ["a"]);
});

test("a first hop knows who connects through it", () => {
  const users = firstHopUsers(CHAIN);
  assert.equal(users.get("a"), "b name");
  assert.equal(users.has("other"), false);
});
