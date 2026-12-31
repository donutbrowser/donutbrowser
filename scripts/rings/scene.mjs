/**
 * One peg with rings, drawn for each pixel: forms from distances, so light and
 * shadow are true. Each picture holds one thing alone, in the light of all.
 */
export const VERTEX = `
attribute vec2 at;
varying vec2 place;
void main() {
  place = at;
  gl_Position = vec4(at, 0.0, 1.0);
}`;

export const FRAGMENT = `
precision highp float;
varying vec2 place;
uniform vec2 half_;    // half the size of the picture
uniform float middle;  // the height of the point in its middle
uniform float rise;    // how far the middle of the picture is over that point
uniform float down;    // the camera looks down: its sine
uniform vec3 lamp;
uniform float rod;     // height of the peg, 0 is none
uniform float count;   // rings on it
uniform float gap;
uniform float share;   // what is left of the top ring
uniform float turn;    // where its opening is
uniform float what;    // 0 floor, 1 ring, 2 peg
uniform float level;   // the ring to draw
uniform float front;   // 1 for only its near half
uniform float tone;    // 0 bright, 1 deep
uniform float night;

const float WIDE = 1.0;
const float REST = 0.34;
const float THICK = 0.31;
const float FLAT = 0.78;

float ring(vec3 p) {
  p.y /= FLAT;
  return (length(vec2(length(p.xz) - WIDE, p.y)) - THICK) * FLAT;
}
float part(vec3 p) {
  p.y /= FLAT;
  float c = cos(turn);
  float s = sin(turn);
  p.xz = mat2(c, -s, s, c) * p.xz;
  float wide = 3.14159265 * share;
  vec2 sc = vec2(sin(wide), cos(wide));
  p.x = abs(p.x);
  float k = sc.y * p.x > sc.x * p.z ? dot(p.xz, sc) : length(p.xz);
  return (sqrt(max(0.0, dot(p, p) + WIDE * WIDE - 2.0 * WIDE * k)) - THICK) * FLAT;
}
float ringAt(vec3 p, float i) {
  vec3 q = p - vec3(0.0, REST + i * gap, 0.0);
  return i > count - 1.5 && share < 0.999 ? part(q) : ring(q);
}
float peg(vec3 p) {
  if (rod <= 0.0) return 1e5;
  float around = length(p.xz);
  float foot = max(around - 0.52, abs(p.y - 0.05) - 0.05) - 0.03;
  float stick = max(length(vec2(around, max(0.0, p.y - rod))) - 0.2, -p.y);
  return min(foot, stick);
}
float all(vec3 p) {
  float near = min(p.y, peg(p));
  if (count > 0.5) {
    float i = clamp(floor((p.y - REST) / gap + 0.5), 0.0, count - 1.0);
    near = min(near, ringAt(p, i));
    if (i > 0.5) near = min(near, ringAt(p, i - 1.0));
  }
  return near;
}
float own(vec3 p) {
  return what < 0.5 ? p.y : what < 1.5 ? ringAt(p, level) : peg(p);
}
float shade(vec3 from, vec3 to, float far) {
  float light = 1.0;
  float t = 0.05;
  for (int i = 0; i < 40; i++) {
    float d = all(from + to * t);
    light = min(light, 9.0 * d / t);
    t += clamp(d, 0.03, 0.6);
    if (light < 0.01 || t > far) break;
  }
  light = clamp(light, 0.0, 1.0);
  return light * light * (3.0 - 2.0 * light);
}
float corner(vec3 p, vec3 n) {
  float dark = 0.0;
  float weight = 1.0;
  for (int i = 1; i < 5; i++) {
    float far = 0.09 * float(i);
    dark += (far - all(p + n * far)) * weight;
    weight *= 0.65;
  }
  return clamp(1.0 - 1.9 * dark, 0.0, 1.0);
}

/* Red is the way from the background of the page to its text, alpha is what the picture covers. */
void main() {
  vec3 way = vec3(0.0, -down, -sqrt(1.0 - down * down));
  vec3 up = vec3(0.0, -way.z, way.y);
  vec3 eye = vec3(0.0, middle, 0.0) + vec3(place.x * half_.x, 0.0, 0.0) + up * (place.y * half_.y + rise) - way * 20.0;
  float t = 6.0;
  float d = 1.0;
  for (int i = 0; i < 160; i++) {
    d = own(eye + way * t);
    if (d < 0.0006 || t > 60.0) break;
    t += d * 0.86;
  }
  gl_FragColor = vec4(0.0);
  if (t > 60.0 || d > 0.01) return;
  vec3 p = eye + way * t;
  if (front > 0.5 && p.z < 0.0) return;
  vec2 e = vec2(0.0012, -0.0012);
  vec3 n = what < 0.5 ? vec3(0.0, 1.0, 0.0) : normalize(e.xyy * own(p + e.xyy) + e.yyx * own(p + e.yyx) + e.yxy * own(p + e.yxy) + e.xxx * own(p + e.xxx));
  vec3 to = lamp - p;
  float far = length(to);
  to /= far;
  float open = shade(p + n * 0.012, to, far);
  float day = max(0.0, dot(n, to)) * open;
  float hollow = corner(p, n);
  if (what < 0.5) {
    // The floor is the page itself: light on it at night, shadow on it by day.
    float edge = 1.0 - smoothstep(0.9, 2.15, length(p.xz));
    float lum = night > 0.5
      ? pow(clamp(0.3 * day * (70.0 / (70.0 + far * far)) * hollow, 0.0, 1.0), 0.62)
      : clamp((1.0 - day * 0.72 - 0.28 * hollow) * 0.42, 0.0, 1.0);
    gl_FragColor = vec4(1.0, 0.0, 0.0, lum * edge);
    return;
  }
  bool wood = what > 1.5;
  float base = wood ? mix(0.2, 0.34, night) : mix(1.0, mix(0.3, 0.17, night), tone);
  float sky = 0.5 + 0.5 * n.y;
  float body = day * 0.86 + (0.1 + 0.16 * sky) * hollow;
  vec3 h = normalize(to - way);
  float shine = pow(max(0.0, dot(n, h)), wood ? 20.0 : 70.0) * open * (wood ? 0.08 : mix(0.26, 0.42, tone));
  float rim = pow(1.0 - max(0.0, dot(n, -way)), 3.0) * hollow * mix(0.1, 0.5, wood ? 0.0 : tone);
  if (!wood) {
    // The dark line where one ring lies on the next.
    float off = (p.y - REST) / gap - level;
    bool meets = off < 0.0 ? level > 0.5 : level < count - 1.5;
    if (meets) body *= 1.0 - 0.75 * smoothstep(0.3, 0.46, abs(off) * gap / 0.5) * (1.0 - smoothstep(0.58, 0.8, gap));
  }
  float lum = clamp(base * body + shine + rim * base, 0.0, 1.0);
  gl_FragColor = vec4(night > 0.5 ? pow(lum, 0.62) : 1.0 - pow(lum, 0.75), 0.0, 0.0, 1.0);
}`;
