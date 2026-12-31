import assert from "node:assert/strict";
import test from "node:test";
import {
  GAP,
  HIGHEST,
  MOST_RINGS,
  nextRingValue,
  Pile,
  pegPlaces,
  ringsOf,
  ringValue,
} from "./model.ts";

const heap = (left, full = left, id = "a") => ({ id, left, full, deep: false });
const run = (pile, seconds, each = () => {}) => {
  for (let t = 0; t < seconds; t += 1 / 240) {
    pile.step(1 / 240);
    each(t);
  }
};

test("a ring stands for a round number and the largest heap has ten at most", () => {
  assert.equal(ringValue([heap(40, 100)]), 10);
  assert.equal(ringValue([heap(1240, 2500), heap(2500, 2500, "b")]), 250);
  assert.equal(ringValue([heap(500, 500)]), 50);
  for (const full of [1, 7, 99, 101, 640, 2500, 6000, 31_000, 1_000_000]) {
    const value = ringValue([heap(full)]);
    const rings = full / value;
    assert.ok(
      rings <= MOST_RINGS + 1e-9 && rings >= MOST_RINGS / 2.5 - 1e-9,
      `${full} ${value}`,
    );
  }
  assert.equal(ringValue([]), 1);
  assert.equal(ringValue([heap(0)]), 1);
});

test("a small heap beside a large one is still a ring or a part of one", () => {
  const heaps = [heap(500), heap(10_000, 10_000, "b")];
  const value = ringValue(heaps);
  assert.ok(ringsOf(500, value) >= 0.4);
  assert.ok(ringsOf(10_000, value) <= HIGHEST);
  assert.equal(ringsOf(9e9, 1), HIGHEST);
});

test("nothing is nothing, and a crumb still shows", () => {
  assert.equal(ringsOf(0, 10), 0);
  assert.equal(ringsOf(-5, 10), 0);
  assert.equal(ringsOf(0.1, 10), 0);
  assert.equal(ringsOf(0.4, 10), 0.07);
  assert.equal(ringsOf(35, 10), 3.5);
});

test("rings fall one after the other and end at the amount", () => {
  const pile = new Pile(0, 5);
  pile.set(4.4);
  assert.equal(pile.falling.length, 5);
  let most = 0;
  let before = 0;
  run(pile, 5, (t) => {
    most = Math.max(most, pile.air().length);
    for (const { y } of pile.air()) assert.ok(y > 0);
    // Until all have landed no ring goes.
    if (t < 0.5) assert.ok(pile.rings.now >= before - 1e-9);
    before = pile.rings.now;
  });
  assert.ok(most > 1 && most <= 6);
  assert.ok(pile.rests);
  assert.ok(Math.abs(pile.rings.now - 4.4) < 0.01);
  assert.ok(Math.abs(pile.gap.now - GAP) < 0.01);
});

test("credits that are spent go from the top without a jump", () => {
  const pile = new Pile(6, 5);
  pile.set(3.2);
  assert.equal(pile.falling.length, 0);
  let before = 6;
  run(pile, 5, () => {
    assert.ok(pile.rings.now <= before + 1e-9 && before - pile.rings.now < 0.1);
    before = pile.rings.now;
  });
  assert.ok(pile.rests && Math.abs(pile.rings.now - 3.2) < 0.01);
});

test("a purchase in the middle of a task, and a task in the middle of a purchase", () => {
  const pile = new Pile(5, 5);
  pile.set(2.5);
  run(pile, 0.4);
  pile.set(8);
  run(pile, 0.3);
  pile.set(7.5);
  run(pile, 6);
  assert.ok(
    pile.rests && Math.abs(pile.rings.now - 7.5) < 0.01,
    String(pile.rings.now),
  );
});

test("without motion the end stands at once", () => {
  const pile = new Pile(0, 5);
  pile.set(3.5, true);
  assert.ok(pile.rests);
  assert.equal(pile.rings.now, 3.5);
});

test("pegs stand around the middle", () => {
  assert.deepEqual(pegPlaces(1), [0]);
  const [a, b] = pegPlaces(2);
  assert.equal(a, -b);
});

test("a purchase does not change what a ring stands for while the heaps fit", () => {
  const month = heap(5577, 12_000);
  const before = nextRingValue(null, [month, heap(1000, 1000, "b")]);
  assert.equal(nextRingValue(before, [month, heap(3500, 3500, "b")]), before);
  // Far more than the pegs can hold needs a new measure.
  const much = [month, heap(before * 40, before * 40, "b")];
  assert.equal(nextRingValue(before, much), ringValue(much));
});
