import assert from "node:assert/strict";
import { readdirSync } from "node:fs";
import test from "node:test";
import { formatDuration, formatTimeAgo } from "./relative-time.ts";

test("a time ago takes the largest whole unit", () => {
  const now = 1_000_000;
  assert.equal(formatTimeAgo(now - 30, now, "en"), "now");
  assert.equal(formatTimeAgo(now - 5 * 60, now, "en"), "5 minutes ago");
  assert.equal(formatTimeAgo(now - 3 * 3600 - 59, now, "en"), "3 hours ago");
  assert.equal(formatTimeAgo(now - 86_400, now, "en"), "yesterday");
  assert.equal(formatTimeAgo(now - 3 * 86_400, now, "fr"), "il y a 3 jours");
  assert.equal(formatTimeAgo(now - 2 * 3600, now, "en", "narrow"), "2h ago");
  assert.equal(formatTimeAgo(now - 86_400, now, "en", "narrow"), "1d ago");
  assert.equal(formatTimeAgo(now - 5, now, "en", "narrow"), "now");
});

test("the short form says that it is past in every language", () => {
  const now = 100_000_000;
  const locales = readdirSync(new URL("../i18n/locales", import.meta.url));
  assert.ok(locales.length >= 11);
  for (const language of locales.map((name) => name.replace(".json", ""))) {
    for (const seconds of [300, 61_200, 172_800, 1_814_400, 10_368_000]) {
      const text = formatTimeAgo(now - seconds, now, language, "narrow");
      assert.doesNotMatch(text, /^[-−]/, `${language}: ${text}`);
      assert.ok(text.length <= 17, `${language}: ${text}`);
    }
  }
  const hours = (language) =>
    formatTimeAgo(now - 61_200, now, language, "narrow").replace(/\s/g, " ");
  assert.equal(hours("ru"), "17 ч назад");
  assert.equal(hours("fr"), "il y a 17 h");
});

test("a duration keeps two units at most, to the minute", () => {
  assert.equal(formatDuration(40, "en"), "0 min");
  assert.equal(formatDuration(5 * 60, "en"), "5 min");
  assert.equal(formatDuration(2 * 3600, "en"), "2 hr");
  assert.equal(formatDuration(2 * 3600 + 5 * 60 + 59, "en"), "2 hr, 5 min");
  assert.equal(
    formatDuration(3 * 86_400 + 4 * 3600 + 7 * 60, "en"),
    "3 days, 4 hr",
  );
  assert.equal(formatDuration(-10, "en"), "0 min");
});
