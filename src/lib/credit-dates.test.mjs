import assert from "node:assert/strict";
import test from "node:test";
import {
  creditDay,
  creditMoment,
  freeCreditDay,
  giftEndDay,
} from "./credit-dates.ts";

const zone = process.env.TZ;
test.afterEach(() => {
  if (zone === undefined) delete process.env.TZ;
  else process.env.TZ = zone;
});

/** Some versions of ICU put a narrow space before AM. */
const plain = (text) => text.replaceAll(/\s/g, " ");

test("the end of a stop is told in the person's time zone and language", () => {
  process.env.TZ = "Asia/Tokyo";
  assert.equal(creditMoment("2026-12-30T20:00:00Z", "de"), "31. Dez., 5:00");
  process.env.TZ = "America/Los_Angeles";
  assert.equal(
    plain(creditMoment("2026-12-30T04:00:00Z", "en")),
    "Dec 29, 8:00 PM",
  );
});

test("the free week ends on the person's day", () => {
  process.env.TZ = "Asia/Tokyo";
  assert.equal(freeCreditDay("2027-01-04T20:00:00Z", "en"), "January 5");
  process.env.TZ = "America/Los_Angeles";
  assert.equal(freeCreditDay("2027-01-04T04:00:00Z", "en"), "January 3");
});

test("a gift ends on the person's day, with its year", () => {
  process.env.TZ = "America/Los_Angeles";
  assert.equal(giftEndDay("2028-01-01T04:00:00Z", "en"), "December 31, 2027");
});

test("a month starts on the cloud's day in every time zone", () => {
  for (const TZ of ["Asia/Tokyo", "America/Los_Angeles"]) {
    process.env.TZ = TZ;
    assert.equal(creditDay("2027-05-03T00:00:00Z", "de"), "3. Mai");
  }
});

test("no date and a broken one give no text", () => {
  for (const iso of [null, undefined, "", "soon"]) {
    assert.equal(creditDay(iso, "en"), "");
    assert.equal(freeCreditDay(iso, "en"), "");
    assert.equal(creditMoment(iso, "en"), "");
  }
});
