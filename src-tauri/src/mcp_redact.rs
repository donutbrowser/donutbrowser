//! An opt-in redact mode for what page tools answer: text that matches the
//! patterns the relay sends, a secret this app holds or a card number is masked,
//! and in a screenshot the boxes of such text, of password fields and of card
//! fields are blacked out ([`crate::mcp_redact_frames`] finds them in every
//! frame). The page itself is never changed.

use std::sync::Mutex;

use serde_json::Value;

/// A pattern ready to match, by name.
type Compiled = Vec<(String, regex_lite::Regex)>;

/// The relay's patterns, compiled, with the source they came from.
static COMPILED: Mutex<Option<(Vec<crate::mcp_policy::RedactPattern>, Compiled)>> =
  Mutex::new(None);

/// The patterns to mask, by name. Empty when the relay sent none.
fn patterns() -> Compiled {
  let wanted = crate::mcp_policy::current()
    .redact
    .map(|policy| policy.patterns)
    .unwrap_or_default();
  let mut guard = COMPILED
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
  if let Some((source, compiled)) = guard.as_ref() {
    if *source == wanted {
      return compiled.clone();
    }
  }
  let compiled: Compiled = wanted
    .iter()
    .filter_map(|pattern| match regex_lite::Regex::new(&pattern.regex) {
      Ok(regex) => Some((pattern.name.clone(), regex)),
      Err(e) => {
        log::warn!("Redact pattern skipped name={} err=\"{e}\"", pattern.name);
        None
      }
    })
    .collect();
  *guard = Some((wanted, compiled.clone()));
  compiled
}

/// The pattern sources, for a script that finds the same text in the page.
pub fn pattern_sources() -> Vec<String> {
  crate::mcp_policy::current()
    .redact
    .map(|policy| policy.patterns.into_iter().map(|p| p.regex).collect())
    .unwrap_or_default()
}

/// `text` with held secrets, card numbers and pattern matches masked.
pub fn text(text: &str) -> String {
  let scrubbed = crate::mcp_secrets::scrub_text(text);
  let mut out = mask_cards(&scrubbed, "[redacted:cardNumber]").into_owned();
  for (name, regex) in patterns() {
    if regex.is_match(&out) {
      out = regex
        .replace_all(&out, format!("[redacted:{name}]").as_str())
        .into_owned();
    }
  }
  out
}

/// Every string in `value`, masked.
pub fn json(value: &mut Value) {
  match value {
    Value::String(s) => *s = text(s),
    Value::Array(items) => items.iter_mut().for_each(json),
    Value::Object(map) => map.values_mut().for_each(json),
    _ => {}
  }
}

/// `text` with each payment card number replaced by `mask`. Only digits that pass
/// the check of a card number count, so an order number stays.
pub fn mask_cards<'a>(text: &'a str, mask: &str) -> std::borrow::Cow<'a, str> {
  let bytes = text.as_bytes();
  let mut out = String::new();
  let mut kept = 0;
  let mut at = 0;
  while at < bytes.len() {
    let starts = bytes[at].is_ascii_digit() && (at == 0 || !bytes[at - 1].is_ascii_digit());
    match starts.then(|| card_end(bytes, at)).flatten() {
      Some(end) => {
        out.push_str(&text[kept..at]);
        out.push_str(mask);
        kept = end;
        at = end;
      }
      None => at += 1,
    }
  }
  if kept == 0 {
    return std::borrow::Cow::Borrowed(text);
  }
  out.push_str(&text[kept..]);
  std::borrow::Cow::Owned(out)
}

/// Where the card number that starts at `start` ends, if one does. The digits
/// can stand in groups, and other digits can follow them.
fn card_end(bytes: &[u8], start: usize) -> Option<usize> {
  let mut digits: Vec<u8> = Vec::with_capacity(CARD_DIGITS.1);
  let mut end = None;
  let mut at = start;
  while at < bytes.len() && digits.len() < CARD_DIGITS.1 {
    if bytes[at].is_ascii_digit() {
      digits.push(bytes[at] - b'0');
      let last = !bytes.get(at + 1).is_some_and(u8::is_ascii_digit);
      if last && digits.len() >= CARD_DIGITS.0 && is_card(&digits) {
        end = Some(at + 1);
      }
    } else if !(matches!(bytes[at], b' ' | b'-')
      && bytes.get(at + 1).is_some_and(u8::is_ascii_digit))
    {
      break;
    }
    at += 1;
  }
  end
}

/// The fewest and the most digits of a card number.
const CARD_DIGITS: (usize, usize) = (13, 19);

fn is_card(digits: &[u8]) -> bool {
  let sum: u32 = digits
    .iter()
    .rev()
    .enumerate()
    .map(|(place, digit)| match (place % 2, u32::from(*digit)) {
      (0, digit) => digit,
      (_, digit) if digit > 4 => digit * 2 - 9,
      (_, digit) => digit * 2,
    })
    .sum();
  (2..=6).contains(&digits[0]) && sum % 10 == 0
}

/// Finds in one frame what to black out, in the frame's own page coordinates:
/// password fields, filled card fields, and fields and text that match a
/// pattern, hold a secret or show a card number. `frames` are the boxes of the
/// frames inside it, whose elements `frameAt(i)` gives back. Runs in a world of
/// its own, so page scripts see nothing.
pub const BOXES_SCRIPT: &str = r#"(function (sources, secrets) {
  const patterns = sources.map((s) => { try { return new RegExp(s); } catch (e) { return null; } }).filter(Boolean);
  const isCard = (digits) => {
    let sum = 0;
    for (let i = 0; i < digits.length; i++) {
      let d = Number(digits[digits.length - 1 - i]);
      if (i % 2) d = d > 4 ? d * 2 - 9 : d * 2;
      sum += d;
    }
    return digits[0] >= '2' && digits[0] <= '6' && sum % 10 === 0;
  };
  const hasCard = (value) => {
    for (const run of value.matchAll(/(?<![0-9])[2-6](?:[ -]?[0-9]){12,}/g)) {
      for (let start = 0; start < run[0].length; start++) {
        if (start && /[0-9]/.test(run[0][start - 1])) continue;
        let digits = '';
        for (let at = start; at < run[0].length && digits.length < 19; at++) {
          if (!/[0-9]/.test(run[0][at])) continue;
          digits += run[0][at];
          if (digits.length >= 13 && !/[0-9]/.test(run[0][at + 1] || '') && isCard(digits)) return true;
        }
      }
    }
    return false;
  };
  const hit = (value) => typeof value === 'string' && value.length > 0
    && (patterns.some((p) => p.test(value)) || secrets.some((s) => s && value.includes(s)) || hasCard(value));
  const PRIVATE = new Set(['cc-number', 'cc-exp', 'cc-exp-month', 'cc-exp-year', 'cc-csc', 'current-password', 'new-password', 'one-time-code']);
  const CARD_NAME = /card.?(?:no\b|num|exp|cvc|cvv|code)|cc.?(?:no\b|num|exp|csc|cvc|cvv)|\b(?:cvc|cvv2?|csc|cvn|pan)\b|security.?code|expir/i;
  const names = (field) => [field.name, field.id, field.placeholder, field.getAttribute('aria-label'), ...[...(field.labels || [])].map((l) => l.textContent)].join(' ');
  const secretField = (field) => field.type === 'password' || (field.value
    && ((field.autocomplete || '').split(/\s+/).some((token) => PRIVATE.has(token)) || CARD_NAME.test(names(field)) || hit(field.value)));
  const boxes = [], frames = [], owners = [];
  const sx = window.scrollX, sy = window.scrollY;
  const box = (r) => [r.left + sx, r.top + sy, r.width, r.height];
  const add = (r) => { if (r.width > 0 && r.height > 0) boxes.push(box(r)); };
  const look = (root) => {
    for (const element of root.querySelectorAll('*')) {
      if (element.matches('input, textarea, select')) {
        if (secretField(element)) add(element.getBoundingClientRect());
      } else if (element.matches('iframe, frame, object, embed')) {
        const r = element.getBoundingClientRect();
        const shown = element.checkVisibility({ opacityProperty: true, visibilityProperty: true });
        if (shown && r.width > 2 && r.height > 2) { frames.push(box(r)); owners.push(element); }
      }
      if (element.shadowRoot) look(element.shadowRoot);
    }
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    let node;
    while ((node = walker.nextNode()) && boxes.length < 2000) {
      if (!hit(node.nodeValue)) continue;
      const range = document.createRange();
      range.selectNodeContents(node);
      for (const r of range.getClientRects()) add(r);
    }
  };
  look(document);
  globalThis.frameAt = (i) => owners[i];
  return { boxes, frames };
})"#;

/// The page area a screenshot shows: its top-left corner in page
/// coordinates, and its CSS width.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clip {
  pub x: f64,
  pub y: f64,
  pub width: f64,
}

/// `image` (png or jpeg) with each box, in page coordinates, filled black.
pub fn black_out(
  image: &[u8],
  format: &str,
  clip: Clip,
  boxes: &[[f64; 4]],
) -> Result<Vec<u8>, String> {
  use image::{GenericImage, ImageFormat, Rgba};
  let image_format = match format {
    "png" => ImageFormat::Png,
    "jpeg" => ImageFormat::Jpeg,
    other => return Err(format!("cannot redact a {other} screenshot")),
  };
  let mut picture =
    image::load_from_memory_with_format(image, image_format).map_err(|e| e.to_string())?;
  if clip.width <= 0.0 || boxes.is_empty() {
    return Ok(image.to_vec());
  }
  let factor = f64::from(picture.width()) / clip.width;
  let (width, height) = (picture.width(), picture.height());
  for [x, y, w, h] in boxes {
    let left = ((x - clip.x) * factor).floor().max(0.0) as u32;
    let top = ((y - clip.y) * factor).floor().max(0.0) as u32;
    let right = (((x + w - clip.x) * factor).ceil().max(0.0) as u32).min(width);
    let bottom = (((y + h - clip.y) * factor).ceil().max(0.0) as u32).min(height);
    for py in top..bottom {
      for px in left..right {
        picture.put_pixel(px, py, Rgba([0, 0, 0, 255]));
      }
    }
  }
  let mut out = std::io::Cursor::new(Vec::new());
  picture
    .write_to(&mut out, image_format)
    .map_err(|e| e.to_string())?;
  Ok(out.into_inner())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn text_matching_a_pattern_is_masked_by_name() {
    crate::mcp_policy::set_for_test(Some(crate::mcp_policy::BridgePolicy {
      redact: Some(crate::mcp_policy::RedactPolicy {
        patterns: vec![
          crate::mcp_policy::RedactPattern {
            name: "oneTimeCode".to_string(),
            regex: r"\b[0-9]{6,8}\b".to_string(),
          },
          crate::mcp_policy::RedactPattern {
            name: "broken".to_string(),
            regex: "(".to_string(),
          },
        ],
      }),
      ..Default::default()
    }));
    assert_eq!(
      text("your code is 482913, price 12"),
      "your code is [redacted:oneTimeCode], price 12"
    );
    let mut value = serde_json::json!({ "rows": ["123456", 7], "note": "none" });
    json(&mut value);
    assert_eq!(value["rows"][0], "[redacted:oneTimeCode]");
    assert_eq!(value["rows"][1], 7);
    assert_eq!(pattern_sources().len(), 2);
    crate::mcp_policy::set_for_test(None);
  }

  #[test]
  fn a_card_number_is_masked_and_an_order_number_is_not() {
    for (shown, masked) in [
      ("4242424242424242", "•"),
      ("Visa 4242 4242 4242 4242, 12/34", "Visa •, 12/34"),
      ("4242 4242 4242 4242 12 34", "• 12 34"),
      ("3782-822463-10005 is Amex", "• is Amex"),
      ("№ 5555555555554444 и 6011 1111 1111 1117", "№ • и •"),
    ] {
      assert_eq!(mask_cards(shown, "•"), masked);
    }
    for kept in [
      "4242 4242 4242 4241",
      "order 9400111899223197428490",
      "1767312000000000",
      "+1 415 555 2671",
      "42",
      "",
    ] {
      assert_eq!(mask_cards(kept, "•"), kept);
    }
  }

  #[test]
  fn boxes_are_blacked_out_where_the_clip_shows_them() {
    let mut picture = image::RgbaImage::from_pixel(20, 10, image::Rgba([255, 255, 255, 255]));
    picture.put_pixel(0, 0, image::Rgba([255, 255, 255, 255]));
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(picture)
      .write_to(&mut png, image::ImageFormat::Png)
      .unwrap();
    // The clip starts at page x 100 and is 10 CSS px wide: 2 image px each.
    let clip = Clip {
      x: 100.0,
      y: 50.0,
      width: 10.0,
    };
    let masked = black_out(png.get_ref(), "png", clip, &[[102.0, 51.0, 2.0, 1.0]]).unwrap();
    let masked = image::load_from_memory(&masked).unwrap().to_rgba8();
    assert_eq!(masked.get_pixel(4, 2).0, [0, 0, 0, 255]);
    assert_eq!(masked.get_pixel(7, 3).0, [0, 0, 0, 255]);
    assert_eq!(masked.get_pixel(8, 2).0, [255, 255, 255, 255]);
    assert_eq!(masked.get_pixel(3, 2).0, [255, 255, 255, 255]);
    assert!(black_out(png.get_ref(), "webp", clip, &[]).is_err());
  }
}
