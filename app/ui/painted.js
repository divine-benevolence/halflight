// The painted style: a house on a hill whose windows are your displays. Raise
// a blind and more lamplight comes out.
//
// The picture is drawn with ordinary canvas shapes and loose strokes, then a
// Kuwahara filter flattens it into patches the way gouache dries, and paper
// grain goes on top. Without WebGL the unfiltered drawing is shown.

export const clamp = (v, low, high) => Math.max(low, Math.min(high, v));
const mix = (a, b, t) => a + (b - a) * t;
const TAU = Math.PI * 2;

/** Repeatable randomness, so nothing jumps between two frames. */
function dice(seed) {
  let a = seed | 0;
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

// ---- colour ----------------------------------------------------------------

const parse = (hex) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
const css = (c, a = 1) => `rgb(${c.map((v) => Math.round(clamp(v, 0, 255))).join(" ")} / ${a})`;
const blend = (a, b, t) => a.map((v, i) => mix(v, b[i], t));

/** By height of the sun: sky top, middle, low; cloud light, middle, shade; light on the land. */
const HOURS = [
  [-14, "#14213d", "#1e3152", "#36527a", "#566c90", "#42587e", "#30456a", "#46568a"],
  [-5, "#26396a", "#565d92", "#bb8291", "#b795a6", "#87789c", "#5c5e89", "#77769f"],
  [1, "#3b6698", "#c99590", "#f4c78f", "#ffe0b8", "#eab59c", "#b98b9b", "#e8b592"],
  [9, "#33739f", "#7bb0c8", "#ecdfb6", "#fff4da", "#ecdcc6", "#b4bcc9", "#fbe8c6"],
  [24, "#2b71ab", "#66aad2", "#c3e2e2", "#fffcf0", "#e2e9ea", "#a8c0d2", "#ffffff"],
].map(([at, ...c]) => [at, ...c.map(parse)]);

function hour(sun, cloud, rain) {
  let i = HOURS.findIndex((h) => h[0] >= sun);
  if (i < 0) i = HOURS.length - 1;
  const [a, b] = [HOURS[Math.max(0, i - 1)], HOURS[i]];
  const t = a === b ? 0 : clamp((sun - a[0]) / (b[0] - a[0]), 0, 1);
  const c = a.slice(1).map((v, k) => blend(v, b[k + 1], t));
  const heavy = clamp((cloud - 0.35) / 0.65, 0, 1);
  return c.map((v, k) => {
    const grey = 0.3 * v[0] + 0.55 * v[1] + 0.15 * v[2];
    const flat = [grey * 0.93, grey * 0.99, grey * 1.04];
    const strength = k === 6 ? 0.5 : 0.85;
    const dark = 1 - rain * heavy * (k === 6 ? 0.22 : 0.3) - heavy * 0.08;
    return blend(v, flat, heavy * strength).map((x) => x * dark);
  });
}

const LAMP = [[0, "#5a3c3a"], [0.2, "#a5623a"], [0.5, "#e9a545"], [0.8, "#f9d272"], [1, "#fff0b8"]].map(([a, c]) => [a, parse(c)]);
function lamp(level) {
  const i = clamp(LAMP.findIndex((l) => l[0] >= level), 1, LAMP.length - 1);
  const [a, b] = [LAMP[i - 1], LAMP[i]];
  return blend(a[1], b[1], clamp((level - a[0]) / (b[0] - a[0]), 0, 1));
}

// ---- springs ----------------------------------------------------------------

class Spring {
  constructor(at, stiffness, damping) {
    Object.assign(this, { at, to: at, speed: 0, stiffness, damping });
  }
  step(dt) {
    for (let left = dt; left > 0; left -= 1 / 120) {
      const h = Math.min(left, 1 / 120);
      this.speed += ((this.to - this.at) * this.stiffness - this.speed * this.damping) * h;
      this.at += this.speed * h;
    }
  }
  settle() {
    this.at = this.to;
    this.speed = 0;
  }
  get resting() {
    return Math.abs(this.to - this.at) < 0.0008 && Math.abs(this.speed) < 0.003;
  }
}

// ---- the filter ---------------------------------------------------------------

const VERTEX = `#version 300 es
in vec2 a; out vec2 uv; void main() { uv = a * .5 + .5; gl_Position = vec4(a, 0., 1.); }`;
const FRAGMENT = `#version 300 es
precision highp float;
in vec2 uv; out vec4 result;
uniform sampler2D picture; uniform vec2 size; uniform float scale;
float hash(vec2 p) { p = fract(p * vec2(123.34, 456.21)); p += dot(p, p + 45.32); return fract(p.x * p.y); }
float noise(vec2 p) {
  vec2 i = floor(p), f = fract(p); f = f * f * (3. - 2. * f);
  return mix(mix(hash(i), hash(i + vec2(1, 0)), f.x), mix(hash(i + vec2(0, 1)), hash(i + 1.), f.x), f.y);
}
void main() {
  vec2 p = uv * size / scale;
  // No ruler-straight edges: a hand wanders a little.
  vec2 wander = vec2(noise(p * .09) + .5 * noise(p * .31), noise(p * .09 + 40.) + .5 * noise(p * .31 + 40.)) - .75;
  vec2 at = uv + wander * 1.15 * scale / size;
  // Of the four corners around a point, take the calmest one's average.
  vec3 best = vec3(0.); float least = 1e9;
  for (int k = 0; k < 4; k++) {
    vec2 way = vec2(k % 2 == 0 ? 1. : -1., k < 2 ? 1. : -1.) * scale * .62 / size;
    vec3 sum = vec3(0.), square = vec3(0.);
    for (int y = 0; y < 4; y++) for (int x = 0; x < 4; x++) {
      vec3 c = texture(picture, at + way * vec2(x, y)).rgb;
      sum += c; square += c * c;
    }
    sum /= 16.; square = abs(square / 16. - sum * sum);
    float spread = dot(square, vec3(1.));
    if (spread < least) { least = spread; best = sum; }
  }
  // Bristle marks and the tooth of the paper.
  float bristle = noise(p * vec2(.10, 1.1) + noise(p * .05) * 5.);
  float tooth = noise(p * 1.35) * .6 + noise(p * 2.7) * .4;
  best *= 1. + (bristle - .5) * .055 + (tooth - .5) * .075;
  result = vec4(best, 1.);
}`;

function makeFilter(canvas) {
  const gl = canvas.getContext("webgl2", { alpha: false, antialias: false, powerPreference: "low-power" });
  if (!gl) return null;
  const program = gl.createProgram();
  for (const [type, source] of [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, FRAGMENT]]) {
    const shader = gl.createShader(type);
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    gl.attachShader(program, shader);
  }
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
    console.error(gl.getProgramInfoLog(program));
    return null;
  }
  gl.useProgram(program);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
  const a = gl.getAttribLocation(program, "a");
  gl.enableVertexAttribArray(a);
  gl.vertexAttribPointer(a, 2, gl.FLOAT, false, 0, 0);
  gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
  for (const p of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T]) gl.texParameteri(gl.TEXTURE_2D, p, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
  gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, true);
  const [size, scaleAt] = ["size", "scale"].map((n) => gl.getUniformLocation(program, n));
  return (picture, scale) => {
    if (gl.isContextLost()) return;
    gl.viewport(0, 0, picture.width, picture.height);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGB, gl.RGB, gl.UNSIGNED_BYTE, picture);
    gl.uniform2f(size, picture.width, picture.height);
    gl.uniform1f(scaleAt, scale);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  };
}

const moonPhase = () => (((Date.now() / 86400000 - 10962.76) / 29.530588) % 1 + 1) % 1;

// ---- the painting ---------------------------------------------------------------

export class Painting {
  /** `onFrame(key, level)` hears where a blind really is. */
  constructor(canvas, onFrame) {
    this.canvas = canvas;
    this.onFrame = onFrame;
    this.calm = matchMedia("(prefers-reduced-motion: reduce)");
    this.filter = makeFilter(canvas);
    this.picture = this.filter ? document.createElement("canvas") : canvas;
    this.g = this.picture.getContext("2d", { alpha: false });
    canvas.addEventListener("webglcontextlost", (e) => e.preventDefault());
    canvas.addEventListener("webglcontextrestored", () => (this.filter = makeFilter(canvas)));
    this.panes = new Map();
    this.house = { width: 380, height: 440, storeys: [], ground: 330, rope: null };
    this.springs = {
      x: new Spring(0.5, 90, 19),
      sun: new Spring(20, 60, 15.5),
      cloud: new Spring(0.3, 30, 11),
      rain: new Spring(0, 30, 11),
      rope: new Spring(0, 200, 19),
    };
    this.range = { peak: 60, trough: 60 };
    this.running = false;
    this.last = 0;
  }

  /** `panes`: [{ key, x, y, w, h, level (0..1), kind: "open" | "waiting" | "shut" }] */
  arrange(house, panes) {
    this.house = { ...this.house, ...house };
    const old = this.panes;
    this.panes = new Map(
      panes.map((p) => {
        const known = old.get(p.key) ?? { blind: new Spring(0, 190, 19) };
        known.blind.to = p.level;
        return [p.key, Object.assign(known, p)];
      }),
    );
    this.wake();
  }

  /** `sky`: any of x, sun, cloud, rain, peak, trough. */
  weather(sky) {
    for (const [k, v] of Object.entries(sky)) {
      if (k in this.springs) this.springs[k].to = v;
      else this.range[k] = v;
    }
    this.wake();
  }

  /** The panel opened: blinds go up one after another. */
  open() {
    this.running = true;
    for (const k of ["x", "sun", "cloud", "rain"]) this.springs[k].settle();
    [...this.panes.values()].forEach((p, i) => {
      p.blind.at = p.blind.speed = 0;
      p.delay = 0.05 + i * 0.08;
    });
    this.wake();
  }

  close() {
    this.running = false;
  }

  wake() {
    if (!this.running || this.frame) return;
    this.last = performance.now();
    this.frame = requestAnimationFrame((t) => this.#tick(t));
  }

  get tone() {
    const { sun, cloud, rain } = this.springs;
    return hour(sun.at, clamp(cloud.at, 0, 1), clamp(rain.at, 0, 1));
  }

  #tick(now) {
    this.frame = null;
    if (!this.running) return;
    const again = () => (this.frame = requestAnimationFrame((t) => this.#tick(t)));
    const springs = [...Object.values(this.springs), ...[...this.panes.values()].map((p) => p.blind)];
    const moving = springs.some((s) => !s.resting);
    // Hand-drawn animation runs at twelve pictures a second, and so do the
    // clouds and the grass. Only what you move yourself is smoother.
    if (!moving && now - this.last < 80 && !this.calm.matches) return again();
    const dt = clamp((now - this.last) / 1000, 0, 0.05);
    this.last = now;
    if (this.calm.matches) springs.forEach((s) => s.settle());
    else {
      for (const s of Object.values(this.springs)) s.step(dt);
      for (const p of this.panes.values()) {
        if (p.delay > 0) p.delay -= dt;
        else p.blind.step(dt);
      }
    }
    for (const [key, p] of this.panes) this.onFrame(key, clamp(p.blind.at, 0, 1));
    this.#paint(this.calm.matches ? 20 : now / 1000);
    if (!this.calm.matches) again();
  }

  #paint(time) {
    const { g, picture, house, springs: s } = this;
    const scale = Math.min(devicePixelRatio || 1, 2);
    const [w, h] = [Math.round(house.width * scale), Math.round(house.height * scale)];
    for (const c of new Set([picture, this.canvas])) if (c.width !== w || c.height !== h) Object.assign(c, { width: w, height: h });

    const cloud = clamp(s.cloud.at, 0, 1);
    const rain = clamp(s.rain.at, 0, 1);
    const tone = this.tone;
    const mood = `${s.sun.at.toFixed(0)} ${cloud.toFixed(1)} ${rain.toFixed(1)}`;
    const place = JSON.stringify([scale, house, [...this.panes.values()].map((p) => [p.x, p.y, p.w, p.h, p.kind])]);

    g.setTransform(scale, 0, 0, scale, 0, 0);
    g.drawImage(this.#layer("sky", place, mood, scale, (g) => this.#sky(g, tone)), 0, 0, house.width, house.height);
    this.#body(g, tone, cloud);
    this.#clouds(g, tone, cloud, time, place, mood, scale);
    g.drawImage(this.#layer("land", place, mood, scale, (g) => this.#land(g, tone)), 0, 0, house.width, house.height);
    this.#smoke(g, tone, time);
    let n = 0;
    for (const p of this.panes.values()) this.#window(g, p, tone, n++, time);
    this.#grass(g, tone, time);
    if (house.rope) this.#rope(g, tone, time);
    if (rain > 0.05) this.#rain(g, tone, rain, time);
    if (this.filter) this.filter(picture, scale);
  }

  /**
   * A picture that is painted again when `shape` or `mood` changes. A new mood
   * can wait: while the sky is dragged, one layer per frame and each at most
   * ten times a second keeps the blinds moving smoothly.
   */
  #layer(name, shape, mood, scale, draw) {
    this.layers ??= {};
    const l = (this.layers[name] ??= { canvas: document.createElement("canvas"), at: 0 });
    const now = performance.now();
    const waits = l.shape === shape && !this.calm.matches && (this.repainted === this.last || now - l.at < 100);
    if (l.shape !== shape || (l.mood !== mood && !waits)) {
      Object.assign(l, { shape, mood, at: now });
      this.repainted = this.last;
      Object.assign(l.canvas, { width: this.house.width * scale, height: this.house.height * scale });
      const g = l.canvas.getContext("2d");
      g.scale(scale, scale);
      g.lineCap = g.lineJoin = "round";
      draw(g);
    }
    return l.canvas;
  }

  #sky(g, [top, middle, low]) {
    const { width, ground } = this.house;
    const roll = dice(7);
    const end = this.#skyline() + 60; // most of the colour above the roof
    const at = (y) => {
      const t = y / end;
      return t < 0.55 ? blend(top, middle, t / 0.55) : blend(middle, low, (t - 0.55) / 0.45);
    };
    g.fillStyle = css(low);
    g.fillRect(0, 0, width, ground);
    // A flat brush, dragged sideways.
    for (let y = -4; y < end + 8; y += 5) {
      for (let x = -40; x < width; x += 34 + roll() * 60) {
        const c = at(clamp(y + (roll() - 0.5) * 22, 0, end)).map((v) => v + (roll() - 0.5) * 7);
        g.strokeStyle = css(c, 0.8);
        g.lineWidth = 7 + roll() * 7;
        g.beginPath();
        g.moveTo(x, y + roll() * 5);
        g.quadraticCurveTo(x + 40, y + (roll() - 0.5) * 9, x + 60 + roll() * 60, y + roll() * 5);
        g.stroke();
      }
    }
  }

  /** Top of the roof, or of the hills when there is no house. */
  #skyline() {
    const { storeys, ground } = this.house;
    return storeys.length ? storeys[0].y - 44 : ground - 60;
  }

  #body(g, [top, , low], cloud) {
    const { springs: s, range, house } = this;
    const sun = s.sun.at;
    const x = mix(0.07, 0.93, s.x.at) * house.width;
    const horizon = house.ground - 40;
    const height = horizon - 84;
    if (sun > -4) {
      const y = horizon - (sun / Math.max(range.peak, 12)) * height;
      const c = blend(parse("#ffd9a0"), parse("#fffbe6"), clamp(sun / 25, 0, 1));
      g.fillStyle = css(blend(low, c, 0.45), 0.55 * (1 - cloud));
      this.#blob(g, x, y, 21, 3);
      g.fillStyle = css(c, 1 - cloud * 0.8);
      this.#blob(g, x, y, 13, 5);
      return;
    }
    const roll = dice(31);
    for (let i = 0; i < 90; i++) {
      const [sx, sy, r] = [roll() * house.width, 6 + roll() * (horizon - 60), 1.1 + roll() * roll() * 1.6];
      g.fillStyle = css(parse("#f3ecd2"), clamp((-sun - 4) / 7, 0, 1) * (1 - cloud) * (0.6 + roll() * 0.4));
      g.fillRect(sx, sy, r * 1.5, r * 1.5);
    }
    const y = horizon - 0.75 * clamp((-sun - 4) / Math.max(range.trough - 4, 8), 0, 1) * height;
    // Lit from the side the real moon is lit from tonight.
    const phase = moonPhase();
    const wax = phase < 0.5 ? 1 : -1;
    const edge = Math.cos(TAU * phase) * 12;
    g.fillStyle = css(blend(top, [120, 130, 160], 0.25));
    this.#blob(g, x, y, 12, 2);
    g.fillStyle = css(parse("#f6edc9"), 1 - cloud * 0.6);
    g.beginPath();
    g.ellipse(x, y, 12, 12, 0, -Math.PI / 2, Math.PI / 2, wax < 0);
    g.ellipse(x, y, Math.abs(edge), 12, 0, Math.PI / 2, -Math.PI / 2, (edge > 0) === (wax > 0));
    g.fill();
  }

  /** A circle as a hand would do it. */
  #blob(g, x, y, r, seed) {
    g.beginPath();
    for (let i = 0; i <= 40; i++) {
      const a = (i / 40) * TAU;
      const k = r * (1 + 0.03 * Math.sin(a * 3 + seed) + 0.02 * Math.sin(a * 5 + seed * 2));
      g.lineTo(x + Math.cos(a) * k, y + Math.sin(a) * k);
    }
    g.fill();
  }

  /** Summer cumulus: a flat bottom and a heap of puffs, in three tones. */
  #cumulus(g, x, base, w, h, seed, [, , , light, half, shade]) {
    const roll = dice(seed);
    const puffs = [];
    for (let i = 0; i < 46; i++) {
      const u = roll() * 2 - 1;
      const lump = 0.62 + 0.38 * Math.sin(u * 5 + seed);
      const up = Math.pow(roll(), 0.8) * Math.pow(1 - u * u, 0.75) * lump;
      puffs.push({ x: x + u * w * 0.5 * (1 - up * 0.25), y: base - up * h, r: (0.055 + 0.075 * roll()) * w * (1.1 - up * 0.45) });
    }
    puffs.sort((a, b) => a.y - b.y);
    // Something to stand on, or gaps between the lowest puffs look cut out.
    for (let u = -0.42; u < 0.45; u += 0.12) puffs.push({ x: x + u * w, y: base, r: w * 0.085 });
    g.save();
    g.beginPath();
    g.rect(x - w, base - h * 2, w * 2, h * 2 + 2);
    g.clip();
    for (const [tone, dx, dy, k, skip] of [[shade, 0, 0, 1.08, 0], [half, -0.12, -0.2, 0.9, 0.1], [light, -0.24, -0.36, 0.68, 0.24]]) {
      for (const p of puffs) {
        if ((base - p.y) / h < skip) continue;
        g.fillStyle = css(tone.map((v) => v + (roll() - 0.5) * 6));
        this.#blob(g, p.x + dx * p.r, p.y + dy * p.r, p.r * k, p.x);
      }
    }
    g.restore();
  }

  #clouds(g, tone, cloud, time, place, mood, scale) {
    const { width } = this.house;
    const base = this.#skyline() + 26;
    // The tower on the right is always there: it would not be a proper summer
    // sky without it. It stays clear of the writing on the left, so clouds
    // sway in place instead of drifting off. x, base, width, height, seed.
    const list = [
      [0.74, 6, 226, 112, 11], [0.2, 10, 190, 52, 5], [0.5, -4, 130, 30, 23],
      [0.02, -2, 180, 64, 47], [1.0, 0, 170, 80, 59], [0.36, 12, 230, 62, 83],
    ];
    const count = clamp(Math.round(1 + cloud * 6), 1, list.length);
    this.#layer("clouds", place, mood, scale, () => {
      // Each cloud on its own sheet, to be pushed around.
      this.sheets = list.slice(0, count).map(([, , w, h, seed]) => {
        const sheet = document.createElement("canvas");
        Object.assign(sheet, { width: w * 1.5 * scale, height: h * 1.7 * scale });
        const c = sheet.getContext("2d");
        c.scale(scale, scale);
        this.#cumulus(c, w * 0.75, h * 1.6, w, h, seed, tone);
        return sheet;
      });
    });
    this.sheets.forEach((sheet, i) => {
      const [x, low, w, h] = list[i];
      const at = x * width + Math.sin(time * 0.045 + i * 2) * (7 + i * 2);
      g.drawImage(sheet, at - w * 0.75, base + low - h * 1.6, w * 1.5, h * 1.7);
    });
    if (cloud > 0.6) {
      const roll = dice(3);
      for (let i = 0; i < 26; i++) {
        g.strokeStyle = css(blend(tone[4], tone[5], 0.5 + roll() * 0.5), (cloud - 0.6) * 1.1);
        g.lineWidth = 12 + roll() * 16;
        g.lineCap = "round";
        const [x, y] = [roll() * width, 78 + roll() * Math.max(30, base - 100)];
        g.beginPath();
        g.moveTo(x - 70, y);
        g.quadraticCurveTo(x, y - 8 * roll(), x + 80, y + 4);
        g.stroke();
      }
    }
  }

  // ---- hill and house ----

  #land(g, tone) {
    const { width, height, ground, storeys } = this.house;
    const light = tone[6];
    const c = (hex, shift = 0) => css(parse(hex).map((v, i) => ((v + shift) * light[i]) / 255));
    const far = (hex, t) => css(blend(parse(hex).map((v, i) => (v * light[i]) / 255), tone[2], t));
    const roll = dice(19);
    const ridge = (y, swell, seed, fill) => {
      g.fillStyle = fill;
      g.beginPath();
      g.moveTo(0, height);
      for (let x = 0; x <= width + 6; x += 6) g.lineTo(x, y + Math.sin(x * 0.011 + seed) * swell + Math.sin(x * 0.037 + seed * 3) * swell * 0.22);
      g.lineTo(width + 6, height);
      g.fill();
    };
    const tree = (x, y, r, dark, bright) => {
      for (const [hex, n, k, dx, dy] of [[dark, 11, 0.62, 0, 0], [bright, 9, 0.34, -0.2, -0.3]]) {
        for (let i = 0; i < n; i++) {
          g.fillStyle = c(hex, (roll() - 0.5) * 14);
          this.#blob(g, x + (roll() - 0.5 + dx) * r * 1.5, y + (roll() - 0.5 + dy) * r * 1.2, r * k * (0.7 + roll() * 0.5), i);
        }
      }
    };
    // Behind a tall house the hills are higher, so there is no empty wall of sky.
    const rise = Math.max(0, ground - this.#skyline() - 130);
    ridge(ground - 62 - rise, 13 + rise * 0.1, 0.6, far("#7d9fae", 0.45));
    ridge(ground - 46 - rise * 0.5, 11 + rise * 0.08, 2.6, far("#6d9b86", 0.22));
    ridge(ground - 30, 7, 4.4, c("#79a35c"));
    for (let x = -4; x < width + 10; x += 13 + roll() * 20) tree(x, ground - 30 + Math.sin(x * 0.011 + 4.4) * 7, 6 + roll() * 6, "#4c7a4c", "#6f9c50");

    ridge(ground - 9, 3, 1.2, c("#86ad4f"));
    for (let i = 0; i < 520; i++) {
      const [x, y] = [roll() * width, ground - 8 + Math.pow(roll(), 1.4) * (height - ground + 10)];
      const deep = clamp((y - ground) / (height - ground), 0, 1);
      g.strokeStyle = css(blend(parse("#8db552"), parse("#41702f"), Math.min(1, 0.1 + deep * 2.4)).map((v, k) => ((v + (roll() - 0.5) * 22) * light[k]) / 255), 0.85);
      g.lineWidth = 4 + roll() * 7;
      g.lineCap = "round";
      g.beginPath();
      g.moveTo(x, y);
      g.quadraticCurveTo(x + 9, y - 2 - roll() * 4, x + 16 + roll() * 22, y + roll() * 3);
      g.stroke();
    }
    if (!storeys.length) return;

    // A telegraph pole, because there is always one.
    const right = Math.max(...storeys.map((s) => s.x + s.w));
    const pole = Math.min(width - 9, right + 20);
    g.strokeStyle = c("#5b4a45");
    g.lineWidth = 3;
    this.#line(g, pole, ground + 6, pole - 2, storeys[0].y - 54);
    g.lineWidth = 2;
    this.#line(g, pole - 12, storeys[0].y - 44, pole + 9, storeys[0].y - 46);
    g.lineWidth = 0.8;
    for (const dx of [-11, 8]) {
      g.beginPath();
      g.moveTo(pole + dx, storeys[0].y - 47);
      g.quadraticCurveTo(width + 20, storeys[0].y - 36, width + 60, storeys[0].y - 60);
      g.moveTo(pole + dx, storeys[0].y - 47);
      g.quadraticCurveTo(pole - 130, storeys[0].y - 22, -30, storeys[0].y - 66);
      g.stroke();
    }

    // The old tree behind the house, taller than the roof.
    const left = Math.min(...storeys.map((s) => s.x));
    g.strokeStyle = c("#5f4a3c");
    g.lineWidth = 9;
    this.#line(g, left + 26, ground, left + 30, storeys[0].y - 50);
    tree(left + 28, storeys[0].y - 52, 36, "#3f6d40", "#74a04b");
    tree(left - 2, storeys[0].y - 26, 25, "#44743f", "#7faa50");
    storeys.forEach((s, i) => this.#storey(g, s, i, c, roll));
    tree(right + 5, ground - 4, 13, "#4a7841", "#80a94e");
  }

  #line(g, x1, y1, x2, y2) {
    g.beginPath();
    g.moveTo(x1, y1);
    g.lineTo(x2, y2);
    g.stroke();
  }

  #storey(g, { x, y, w, h }, index, c, roll) {
    const top = index === 0;
    if (top) {
      g.fillStyle = c("#8e5e4c");
      g.fillRect(x + w * 0.72, y - 58, 19, 40);
      g.fillStyle = c("#6d463c");
      g.fillRect(x + w * 0.72 - 3, y - 61, 25, 7);
    }
    // Plaster, uneven as plaster is.
    const last = index === this.house.storeys.length - 1;
    g.fillStyle = c("#efe2c4");
    g.fillRect(x, y, w, last ? h : h + 16);
    for (let i = 0; i < 70; i++) {
      g.strokeStyle = c("#efe2c4", (roll() - 0.62) * 26);
      g.lineWidth = 4 + roll() * 6;
      const [sx, sy] = [x + 4 + roll() * (w - 8), y + 4 + roll() * (h - 8)];
      this.#line(g, sx, sy, clamp(sx + (roll() - 0.5) * 30, x + 3, x + w - 3), sy + (roll() - 0.5) * 6);
    }
    g.fillStyle = c("#c9b390");
    g.fillRect(x, y, w, 9); // shadow of the eaves
    g.fillStyle = c("#77533c");
    for (const bx of [x - 1, x + w - 6]) g.fillRect(bx, y, 7, last ? h : h + 16);
    g.fillStyle = c("#9a8f86");
    if (last) g.fillRect(x - 3, y + h - 6, w + 6, 9);

    // Tiles in rows, no two the same blue.
    const tall = top ? 40 : 15;
    const lean = top ? 26 : 8;
    const over = 13;
    const rows = Math.round(tall / 8);
    for (let r = 0; r < rows; r++) {
      const t0 = r / rows;
      const inset = lean * (1 - t0) - over * t0;
      const [from, to] = [x + inset, x + w - inset];
      const ry = y - tall + t0 * tall;
      g.fillStyle = c("#4d6d7c");
      g.fillRect(from, ry, to - from, 9.5);
      const step = 11;
      for (let tx = from - (r % 2) * 5; tx < to - 3; tx += step) {
        g.fillStyle = c(["#5d8090", "#668a96", "#557687", "#6f8f93"][Math.floor(roll() * 4)], (roll() - 0.5) * 12);
        const left = Math.max(tx, from);
        g.beginPath();
        g.roundRect(left, ry, Math.min(step - 1.2, to - left), 8, [0, 0, 4, 4]);
        g.fill();
      }
    }
    if (top) {
      g.fillStyle = c("#46626f");
      g.fillRect(x + lean - 5, y - tall - 5, w - 2 * lean + 10, 7);
    }
    g.fillStyle = c("#5e4434");
    g.fillRect(x - over, y - 1, w + 2 * over, 4);
  }

  #smoke(g, tone, time) {
    const s = this.house.storeys[0];
    if (!s) return;
    // Oldest first, so the thin end lies behind.
    const puffs = Array.from({ length: 6 }, (_, i) => (time * 0.07 + i / 6) % 1).sort((a, b) => b - a);
    for (const [i, t] of puffs.entries()) {
      g.fillStyle = css(blend(blend(tone[3], tone[4], 0.5), tone[1], 0.25 + t * 0.6));
      this.#blob(g, s.x + s.w * 0.72 + 10 + t * 26 + Math.sin(t * 6 + i) * 4, s.y - 66 - t * 34, 3.5 + 6 * Math.sin(t * Math.PI * 0.85), 1);
    }
  }

  // ---- windows ----

  #window(g, p, tone, n, time) {
    const light = tone[6];
    const c = (hex) => css(parse(hex).map((v, i) => (v * light[i]) / 255));
    const { x, y, w, h } = p;
    const level = clamp(p.blind.at, 0, 1);
    g.fillStyle = c("#6b4833");
    g.fillRect(x - 5, y - 5, w + 10, h + 10);
    g.fillStyle = c("#8a6246");
    g.fillRect(x - 5, y - 5, w + 10, 3);
    g.fillRect(x - 8, y + h + 3, w + 16, 5);

    if (p.kind === "shut") {
      const planks = Math.max(4, Math.round(w / 15));
      for (let i = 0; i < planks; i++) {
        g.fillStyle = c(i % 2 ? "#8d7a63" : "#978369");
        g.fillRect(x + (i * w) / planks, y, w / planks - 1, h);
      }
      g.fillStyle = c("#75624e");
      for (const k of [0.2, 0.75]) g.fillRect(x, y + h * k, w, 7);
      return;
    }

    g.save();
    g.beginPath();
    g.rect(x, y, w, h);
    g.clip();
    // Lamplight is its own colour, whatever the hour outside.
    const room = lamp(level);
    g.fillStyle = css(room);
    g.fillRect(x, y, w, h);
    g.fillStyle = css(blend(room, [255, 250, 220], 0.35), 0.75);
    this.#blob(g, x + w * 0.68, y + h * 0.5, h * 0.34, 2);
    this.#still(g, n % 4, x, y + h, w, css(room.map((v, i) => v * [0.5, 0.4, 0.42][i])), time);

    // The blind. Its lower edge swings when it is moved quickly.
    const swing = clamp(p.blind.speed * 1.6, -5, 5) + (p.kind === "waiting" ? Math.sin(time * 3) * 1.6 : 0);
    const edge = y + (1 - level) * h;
    const cloth = blend(parse("#ece0c0").map((v, i) => (v * light[i]) / 255), room, 0.18 + 0.2 * level);
    g.fillStyle = css(cloth);
    g.beginPath();
    g.moveTo(x, y);
    g.lineTo(x + w, y);
    g.lineTo(x + w, edge - swing);
    g.lineTo(x, edge + swing);
    g.fill();
    g.strokeStyle = css(cloth.map((v) => v * 0.87));
    g.lineWidth = 1.2;
    for (let fold = edge - 9; fold > y + 4; fold -= 9) {
      const k = swing * ((fold - y) / Math.max(edge - y, 1));
      this.#line(g, x, fold + k, x + w, fold - k);
    }
    g.strokeStyle = c("#7a5238");
    g.lineWidth = 3.5;
    this.#line(g, x, edge + swing - 1, x + w, edge - swing - 1);
    g.fillStyle = c("#a58260");
    g.fillRect(x, y, w, 5);
    g.restore();

    // The tag on its cord; the page writes the number on it.
    const tag = clamp(edge, y + 16, y + h - 13);
    g.fillStyle = css(blend(parse("#fffaea"), parse("#fffaea").map((v, i) => (v * light[i]) / 255), 0.18));
    g.save();
    g.translate(x + w / 2, tag);
    g.rotate(swing * 0.02);
    g.fillRect(-20, -12, 40, 24);
    g.restore();
  }

  /** Something on the sill, a different thing in every window. */
  #still(g, which, x, base, w, colour, time) {
    g.fillStyle = g.strokeStyle = colour;
    g.lineCap = "round";
    const at = (dx) => x + w * 0.2 + dx;
    if (which === 0) {
      // The cat. Its tail moves now and then.
      this.#blob(g, at(4), base - 9, 10, 1);
      this.#blob(g, at(-1), base - 22, 6.5, 2);
      g.beginPath();
      g.moveTo(at(-7), base - 24);
      g.lineTo(at(-6), base - 33);
      g.lineTo(at(-1), base - 28);
      g.lineTo(at(3), base - 33);
      g.lineTo(at(5), base - 23);
      g.fill();
      const flick = Math.sin(time * 1.3) > 0.4 ? Math.sin(time * 5) * 4 : 0;
      g.lineWidth = 3.5;
      g.beginPath();
      g.moveTo(at(12), base - 3);
      g.quadraticCurveTo(at(24), base - 2, at(22), base - 13 + flick);
      g.stroke();
    } else if (which === 1) {
      g.beginPath();
      g.moveTo(at(-7), base - 14);
      g.lineTo(at(9), base - 14);
      g.lineTo(at(6), base);
      g.lineTo(at(-4), base);
      g.fill();
      g.lineWidth = 2;
      for (const [dx, up] of [[-12, 30], [-4, 38], [5, 36], [14, 28]]) {
        g.beginPath();
        g.moveTo(at(1), base - 14);
        g.quadraticCurveTo(at(dx * 0.4), base - up, at(dx), base - up);
        g.stroke();
        g.beginPath();
        g.ellipse(at(dx), base - up, 6, 3, dx * 0.05, 0, TAU);
        g.fill();
      }
    } else if (which === 2) {
      // A kettle.
      this.#blob(g, at(3), base - 9, 11, 4);
      g.fillRect(at(-7), base - 4, 20, 4);
      g.lineWidth = 3;
      this.#line(g, at(12), base - 10, at(20), base - 18);
      g.lineWidth = 2;
      g.beginPath();
      g.arc(at(3), base - 19, 8, Math.PI, 0);
      g.stroke();
      g.fillRect(at(1), base - 23, 4, 4);
    } else {
      [[18, 5], [22, 6], [16, 5], [20, 6]].reduce((y, [bw, bh], i) => {
        g.fillRect(at(-8 + (i % 2) * 3), y - bh, bw, bh - 1);
        return y - bh;
      }, base);
    }
  }

  // ---- in front ----

  #grass(g, tone, time) {
    const { width, ground, height } = this.house;
    const light = tone[6];
    const roll = dice(77);
    g.lineCap = "round";
    for (let i = 0; i < 150; i++) {
      const [x, y, tall] = [roll() * width, ground + 3 + roll() * roll() * (height - ground) * 0.4, 5 + roll() * 9];
      const wind = Math.sin(time * 1.5 + x * 0.025) * 2.4 + Math.sin(time * 3.1 + x * 0.09) * 0.8;
      const [a, b] = [roll(), roll()];
      g.strokeStyle = css(blend(parse("#9cc257"), parse("#4b7d36"), a).map((v, k) => (v * light[k]) / 255));
      g.lineWidth = 1.4 + b * 1.4;
      g.beginPath();
      g.moveTo(x, y);
      g.quadraticCurveTo(x + 1, y - tall * 0.6, x + (b - 0.5) * 7 + wind, y - tall);
      g.stroke();
      if (i % 9 === 0) {
        g.fillStyle = css(parse(["#fff6e0", "#f3b2a0", "#f6d873"][i % 3]).map((v, k) => (v * light[k]) / 255));
        this.#blob(g, x + (b - 0.5) * 7 + wind, y - tall, 2.1, i);
      }
    }
    // Lamplight on the lawn after dark, as flat shapes.
    const dark = clamp((-this.springs.sun.at + 2) / 8, 0, 1);
    if (dark > 0) {
      for (const p of this.panes.values()) {
        if (p.kind === "shut" || p.y + p.h < ground - 60) continue;
        const level = clamp(p.blind.at, 0, 1);
        g.fillStyle = css(lamp(level), 0.5 * dark * Math.min(1, level * 1.6));
        g.beginPath();
        g.moveTo(p.x + 4, ground + 6);
        g.lineTo(p.x + p.w - 4, ground + 6);
        g.lineTo(p.x + p.w + 10, ground + 12 + 34 * level);
        g.lineTo(p.x - 10, ground + 12 + 34 * level);
        g.fill();
      }
    }
  }

  #rope(g, tone, time) {
    const { from, to, y } = this.house.rope;
    const s = this.springs.rope;
    const level = clamp(s.at, 0, 1);
    const light = tone[6];
    const c = (hex) => css(parse(hex).map((v, i) => (v * light[i]) / 255));
    g.lineCap = "round";
    g.strokeStyle = c("#6e4c38");
    g.lineWidth = 4;
    for (const x of [from - 7, to + 7]) this.#line(g, x, y - 13, x + 0.6, y + 24);
    const x = mix(from, to, level);
    const sag = 3 + 8 * Math.sin(Math.PI * clamp((x - from) / (to - from), 0.04, 0.96));
    const hang = y - 10 + sag;
    g.strokeStyle = c("#ead9b0");
    g.lineWidth = 1.7;
    g.beginPath();
    g.moveTo(from - 7, y - 10);
    g.quadraticCurveTo((from + x) / 2, hang - 1, x, hang);
    g.quadraticCurveTo((to + x) / 2, hang - 1, to + 7, y - 10);
    g.stroke();
    g.save();
    g.translate(x, hang);
    g.rotate(clamp(-s.speed * 0.22, -0.6, 0.6) + Math.sin(time * 1.4) * 0.035);
    const paper = lamp(0.25 + level * 0.75);
    g.fillStyle = css(paper);
    g.beginPath();
    g.ellipse(0, 14, 9.5, 11, 0, 0, TAU);
    g.fill();
    g.strokeStyle = css(paper.map((v) => v * 0.72));
    g.lineWidth = 0.9;
    for (const dy of [8, 12, 16, 20]) this.#line(g, -8.5, dy, 8.5, dy);
    g.fillStyle = c("#4c3730");
    g.fillRect(-5, 1.5, 10, 3.5);
    g.fillRect(-5, 23.5, 10, 3);
    g.restore();
  }

  #rain(g, tone, rain, time) {
    const { width, height } = this.house;
    const roll = dice(Math.floor(time * 12));
    g.strokeStyle = css(blend(tone[3], [235, 242, 246], 0.5), 0.5);
    g.lineCap = "round";
    for (let i = 0; i < 70 * rain; i++) {
      const [x, y, l] = [roll() * (width + 40), roll() * height, 9 + roll() * 16];
      g.lineWidth = 0.8 + roll() * 0.8;
      this.#line(g, x, y, x - l * 0.22, y + l);
    }
  }
}
