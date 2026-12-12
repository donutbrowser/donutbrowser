//! An opt-in redact mode for what page tools answer: text that matches the
//! patterns the relay sends, or a secret this app holds, is masked, and in a
//! screenshot the boxes of such text and of password fields are blacked out.
//! The page itself is never changed.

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

/// `text` with held secrets and pattern matches masked.
pub fn text(text: &str) -> String {
  let mut out = crate::mcp_secrets::scrub_text(text).into_owned();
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

/// Finds, in the page's own coordinates, the boxes to black out: password
/// fields, fields and text that match a pattern or hold a secret. Runs in a
/// world of its own, so page scripts see nothing.
pub const BOXES_SCRIPT: &str = r#"(function (sources, secrets) {
  const patterns = sources.map((s) => { try { return new RegExp(s); } catch (e) { return null; } }).filter(Boolean);
  const hit = (value) => typeof value === 'string' && value.length > 0
    && (patterns.some((p) => p.test(value)) || secrets.some((s) => s && value.includes(s)));
  const boxes = [];
  const sx = window.scrollX, sy = window.scrollY;
  const add = (r) => { if (r.width > 0 && r.height > 0) boxes.push([r.left + sx, r.top + sy, r.width, r.height]); };
  for (const field of document.querySelectorAll('input, textarea')) {
    if (field.type === 'password' || hit(field.value)) add(field.getBoundingClientRect());
  }
  const walker = document.createTreeWalker(document.body || document.documentElement, NodeFilter.SHOW_TEXT);
  let node;
  while ((node = walker.nextNode()) && boxes.length < 2000) {
    if (!hit(node.nodeValue)) continue;
    const range = document.createRange();
    range.selectNodeContents(node);
    for (const r of range.getClientRects()) add(r);
  }
  return boxes;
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
