import { Painting, clamp } from "./painted.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const $ = (id) => document.getElementById(id);
const clone = (id) => $(id).content.firstElementChild.cloneNode(true);

const WIDTH = 380;

let state = null;
let visible = true;
const panes = new Map();

/** Made when first needed: the plain style never pays for it. */
let painting = null;
const painted = () => document.documentElement.dataset.style === "painted";

// ---- handling light ------------------------------------------------------

/**
 * Turns an element into a slider. `toValue(event)` maps a pointer to 0..100,
 * `send` gets at most one value per frame. While the user holds it, or let go
 * a moment ago, `show` is ignored: a reading that is a moment old must not
 * pull the light back.
 */
function control(el, { toValue, draw, send }) {
  let value = 0;
  let held = false;
  let quietUntil = 0;
  let queued = false;
  const put = (v) => {
    value = clamp(Math.round(v), 0, 100);
    el.setAttribute("aria-valuenow", value);
    el.setAttribute("aria-valuetext", `${value}%`);
    draw(value);
  };
  const change = (v) => {
    const before = value;
    put(v);
    quietUntil = performance.now() + 900;
    if (value === before || queued) return;
    queued = true;
    requestAnimationFrame(() => {
      queued = false;
      send(value);
    });
  };
  const usable = () => el.getAttribute("aria-disabled") !== "true";

  el.addEventListener("pointerdown", (e) => {
    if (e.button || !usable()) return;
    held = true;
    el.setPointerCapture(e.pointerId);
    change(toValue(e));
  });
  el.addEventListener("pointermove", (e) => held && change(toValue(e)));
  for (const end of ["pointerup", "pointercancel", "lostpointercapture"]) el.addEventListener(end, () => (held = false));
  el.addEventListener(
    "wheel",
    (e) => {
      e.preventDefault();
      if (usable()) change(value - Math.sign(e.deltaY || -e.deltaX) * 2);
    },
    { passive: false },
  );
  el.addEventListener("keydown", (e) => {
    const steps = { ArrowUp: 1, ArrowRight: 1, ArrowDown: -1, ArrowLeft: -1, PageUp: 10, PageDown: -10, Home: -100, End: 100 };
    if (!(e.key in steps) || !usable()) return;
    e.preventDefault();
    change(value + steps[e.key]);
  });
  return {
    show(v) {
      if (!held && performance.now() >= quietUntil) put(v);
    },
  };
}

function pane(key) {
  if (!panes.has(key)) {
    const el = clone("pane-template");
    const p = { el, level: 0 };
    panes.set(key, p);
    p.control = control(el, {
      toValue: (e) => {
        const box = el.getBoundingClientRect();
        return painted() ? ((box.bottom - e.clientY) / box.height) * 100 : ((e.clientX - box.left) / box.width) * 100;
      },
      draw: (v) => {
        p.level = v;
        if (preview === null) light(key, v);
      },
      send: (level) => invoke("set_level", { key, level }),
    });
    const point = (on) => {
      pointed = on ? key : null;
      drawCaption();
    };
    for (const [event, on] of [["pointerenter", true], ["pointerleave", false], ["focus", true], ["blur", false]]) {
      el.addEventListener(event, () => point(on));
    }
  }
  return panes.get(key);
}

/** Shows a level, 0..100, without sending it anywhere. */
function light(key, level) {
  const { el } = panes.get(key);
  for (const b of el.querySelectorAll("b")) b.textContent = Math.round(level);
  const drawn = painted() && painting?.panes.get(key);
  if (drawn) {
    drawn.blind.to = level / 100;
    painting.wake();
  } else {
    el.style.setProperty("--level", level / 100);
  }
}

const ROPE = { from: 58, to: WIDTH - 78 };
const all = control($("all"), {
  toValue: (e) => {
    const box = $("all").getBoundingClientRect();
    return (painted() ? (e.clientX - ROPE.from) / (ROPE.to - ROPE.from) : (e.clientX - box.left) / box.width) * 100;
  },
  draw: (v) => {
    $("all").style.setProperty("--level", v / 100);
    if (painting) {
      painting.springs.rope.to = v / 100;
      painting.wake();
    }
  },
  send: (level) => invoke("set_all", { level }),
});

// ---- the displays --------------------------------------------------------

const lit = (d) => d.status !== "unsupported" && d.level !== null;

/** Displays in rows, top to bottom, as they stand on the desk; three fit side by side. */
function rowsOf(displays) {
  const list = displays
    .map((d, i) => ({ d, b: d.bounds ?? { x: 1e6 + i, y: 0, w: 1920, h: 1080 } }))
    .sort((a, b) => a.b.y - b.b.y);
  const rows = [];
  for (const item of list) {
    const { b } = item;
    const row = rows.find((r) => {
      const shared = Math.min(r.bottom, b.y + b.h) - Math.max(r.top, b.y);
      return shared > 0.4 * Math.min(r.bottom - r.top, b.h) && r.items.length < 3;
    });
    if (row) row.items.push(item);
    else rows.push({ top: b.y, bottom: b.y + b.h, items: [item] });
  }
  for (const r of rows) r.items.sort((a, b) => a.b.x - b.b.x);
  return rows;
}

function drawDisplays() {
  const { displays } = state;
  const rows = rowsOf(displays);
  const nodes = rows.flatMap((r) => r.items).map(({ d }) => {
    const { el, control } = pane(d.key);
    el.setAttribute("aria-disabled", !lit(d));
    el.setAttribute("aria-label", d.name);
    el.setAttribute("aria-orientation", painted() ? "vertical" : "horizontal");
    for (const n of el.querySelectorAll(".name")) {
      n.textContent = d.name;
      n.title = d.name;
    }
    for (const b of el.querySelectorAll("b")) b.hidden = !lit(d);
    if (lit(d)) control.show(d.level);
    return el;
  });
  // Replacing nodes would end a drag, so only touch the list when it changed.
  const box = $("panes");
  if (nodes.length !== box.children.length || nodes.some((n, i) => box.children[i] !== n)) box.replaceChildren(...nodes);
  for (const key of panes.keys()) if (!displays.some((d) => d.key === key)) panes.delete(key);

  drawCaption();
  const several = displays.filter(lit);
  $("all").hidden = several.length < 2;
  if (several.length > 1) all.show(several.reduce((sum, d) => sum + d.level, 0) / several.length);
  if (painted()) buildHouse(rows);
}

/**
 * Where things are in the painting. Only painted.css reads these, so nothing
 * is left behind when the style changes.
 */
function place(el, box) {
  for (const [k, v] of Object.entries(box)) el.style.setProperty(`--${k}`, `${v}px`);
}

/** One window per display, one storey per row of displays. */
function buildHouse(rows) {
  painting ??= new Painting($("picture"), (key, level) => panes.get(key)?.el.style.setProperty("--level", level.toFixed(4)));
  const [gap, side] = [18, 20];
  const tall = rows.length > 1 ? 92 : 120;
  const sized = rows.map((row) => {
    const items = row.items.map(({ d, b }) => {
      const h = d.kind === "builtin" ? tall * 0.84 : tall;
      return { d, h, w: clamp((b.w / b.h) * h, 78, 190) };
    });
    // Too wide for the panel: the wide ones give way, down to one width.
    const room = WIDTH - 44 - 2 * side - gap * (items.length - 1);
    const extra = items.reduce((sum, i) => sum + i.w, 0) - room;
    if (extra > 0) {
      const least = Math.min(78, room / items.length);
      const spare = items.reduce((sum, i) => sum + i.w - least, 0);
      for (const i of items) i.w -= spare ? (extra * (i.w - least)) / spare : extra / items.length;
    }
    return { items, w: items.reduce((sum, i) => sum + i.w, 0) + gap * (items.length - 1) };
  });
  const wide = Math.max(200, ...sized.map((r) => r.w + 2 * side));
  const left = (WIDTH - wide) / 2;
  let y = rows.length > 1 ? 196 : 214;
  const storeys = [];
  const windows = [];
  sized.forEach(({ items, w }, i) => {
    if (i) y += 15;
    storeys.push({ x: left, y, w: wide, h: tall + 54 });
    let x = (WIDTH - w) / 2;
    for (const item of items) {
      const top = y + 18 + tall - item.h;
      windows.push({ ...item, x, y: top });
      place(panes.get(item.d.key).el, { x, y: top, w: item.w, h: item.h });
      x += item.w + gap;
    }
    y += tall + 54;
  });
  if (!rows.length) y += 90;
  const ground = y;

  y += 8;
  place($("caption"), { y: y + 2 });
  if ($("caption").textContent) y += 58;
  const rope = $("all").hidden ? null : { ...ROPE, y: y + 24 };
  if (rope) {
    place($("all"), { y });
    y += 50;
  }
  place($("home").querySelector("footer"), { y: y + 2 });
  const height = y + 42;
  place($("home"), { h: height });
  place($("sky"), { h: ground - 40 });
  place($("picture"), { h: height });
  painting.arrange(
    { width: WIDTH, height, storeys, ground, rope },
    windows.map(({ d, x, y, w, h }) => ({
      key: d.key, x, y, w, h,
      level: lit(d) ? levelNow(d) / 100 : 0,
      kind: d.status === "unsupported" ? "shut" : d.status === "connecting" ? "waiting" : "open",
    })),
  );
}

let pointed = null;
function drawCaption() {
  if (!state) return;
  const { displays, scanned } = state;
  // The one being pointed at, or else the first with something to say.
  const d = displays.find((d) => d.key === pointed && d.note) ?? displays.find((d) => d.note);
  const text = !displays.length
    ? scanned ? "No displays found. If one is connected, look again." : "Looking for displays…"
    : d ? `${displays.length > 1 ? `${d.name}: ` : ""}${d.note}` : "";
  if ($("caption").textContent !== text) $("caption").textContent = text;
}

// ---- the sky -------------------------------------------------------------

/** Quarter of the day being previewed, or null for the present. */
let preview = null;

const clock = (part) => {
  const minutes = Math.round(part * 1440) % 1440;
  return `${String(Math.floor(minutes / 60)).padStart(2, "0")}:${String(minutes % 60).padStart(2, "0")}`;
};

/** Without a city the sky keeps to the clock: up at six, down at six. */
function guessedDay() {
  const d = new Date();
  const sun = Array.from({ length: 97 }, (_, q) => 60 * Math.sin(((q / 4 - 6) / 12) * Math.PI));
  return { sun, sky: [], levels: null, now: (d.getHours() * 60 + d.getMinutes()) / 1440 };
}
const today = () => state.auto.today ?? guessedDay();

const applyTrim = (auto, trim) => (trim < 0 ? auto * (1 + trim) : auto + (100 - auto) * trim);

/** What to show for a display: the previewed moment, or its real level. */
function levelNow(d) {
  const levels = state.auto.today?.levels;
  return preview !== null && levels && state.auto.on ? applyTrim(levels[preview], d.trim) : panes.get(d.key).level;
}

function drawSky() {
  const { auto } = state;
  const day = today();
  const part = preview === null ? day.now : preview / 96;
  const weather = day.sky[Math.round(part * 96)];
  const live = auto.on && auto.place;
  const choosing = auto.on && !auto.place;

  $("auto-on").checked = auto.on;
  showPicker($("auto-place"), choosing);
  const [title, sub] = $("where").children;
  title.textContent = live ? auto.place : choosing ? "Which city?" : "Follow the sky";
  sub.textContent =
    preview !== null
      ? [clock(part), weather?.label, live && `${day.levels[preview]}%`].filter(Boolean).join(", ")
      : live
        ? [auto.sky ?? (auto.sky_failed ? "No weather, sun only" : null), `${auto.level}%`].filter(Boolean).join(", ")
        : choosing
          ? "Brightness will follow its sun and clouds"
          : "Brightness set by sun and weather";

  const sky = $("sky");
  sky.setAttribute("aria-valuenow", Math.round(part * 96));
  sky.setAttribute("aria-valuetext", sub.textContent);
  sky.setAttribute("aria-disabled", !live);

  if (!painted()) {
    if (live) {
      const now = Math.min(95, Math.floor(part * 96));
      if (sky.children.length !== 48) sky.replaceChildren(...Array.from({ length: 48 }, () => document.createElement("i")));
      [...sky.children].forEach((bar, i) => {
        bar.style.height = `${day.levels[i * 2]}%`;
        bar.className = i * 2 < now - 1 ? "gone" : i * 2 <= now ? "now" : "";
      });
    }
    return;
  }
  sky.replaceChildren();
  painting ??= new Painting($("picture"), (key, level) => panes.get(key)?.el.style.setProperty("--level", level.toFixed(4)));
  const i = Math.min(95, Math.floor(part * 96));
  const code = weather?.code ?? 0;
  const sun = day.sun[i] + (day.sun[i + 1] - day.sun[i]) * (part * 96 - i);
  painting.weather({
    x: part,
    sun,
    peak: Math.max(...day.sun),
    trough: -Math.min(...day.sun),
    cloud: (weather?.cloud ?? 25) / 100,
    rain: code >= 80 && code !== 85 && code !== 86 ? 1 : code >= 51 && code < 70 ? 0.7 : 0,
  });
  // Names are painted on the wall, which gets dark in the evening.
  $("home").style.setProperty("--wall-ink", sun < -1.5 ? "#fff6e0" : "#3a2a20");
}

/** Travel through the day by dragging the sky. Nothing is sent to a display. */
function look(quarter) {
  preview = quarter === null ? null : clamp(Math.round(quarter), 0, 96);
  drawSky();
  for (const d of state.displays) if (lit(d)) light(d.key, levelNow(d));
}
{
  const sky = $("sky");
  const at = (e) => (painted() ? (e.clientX / WIDTH - 0.07) / 0.86 : e.clientX / WIDTH) * 96;
  sky.addEventListener("pointerdown", (e) => {
    if (e.button) return;
    sky.setPointerCapture(e.pointerId);
    look(at(e));
  });
  sky.addEventListener("pointermove", (e) => sky.hasPointerCapture(e.pointerId) && look(at(e)));
  for (const end of ["pointerup", "pointercancel", "blur"]) sky.addEventListener(end, () => preview !== null && look(null));
  sky.addEventListener("keydown", (e) => {
    const step = { ArrowLeft: -2, ArrowDown: -2, ArrowRight: 2, ArrowUp: 2 }[e.key];
    if (!step) return;
    e.preventDefault();
    look((preview ?? today().now * 96) + step);
  });
}

// ---- choosing a city -----------------------------------------------------

function placePicker(done) {
  const form = clone("place-template");
  const [input, list, note] = [form.querySelector("input"), form.querySelector("ul"), form.querySelector("p")];
  let timer;
  let latest = 0;
  const say = (text) => {
    note.hidden = !text;
    note.textContent = text ?? "";
  };
  const search = async () => {
    clearTimeout(timer);
    const name = input.value.trim();
    const mine = ++latest;
    if (name.length < 2) {
      list.replaceChildren();
      return say(null);
    }
    try {
      const hits = await invoke("search_place", { name });
      if (mine !== latest) return;
      say(hits.length ? null : `No city called “${name}”. Check the spelling, or try a larger one nearby.`);
      list.replaceChildren(
        ...hits.map(({ place, detail }) => {
          const li = document.createElement("li");
          const b = document.createElement("button");
          b.type = "button";
          const where = document.createElement("span");
          where.textContent = detail && ` ${detail}`;
          b.append(place.name, where);
          b.addEventListener("click", () => {
            invoke("update", { patch: { place, on: true } });
            done();
          });
          li.append(b);
          return li;
        }),
      );
    } catch {
      if (mine === latest) say("City search needs an internet connection. Try again once you're online.");
    }
  };
  input.addEventListener("input", () => {
    clearTimeout(timer);
    timer = setTimeout(search, 300);
  });
  form.addEventListener("submit", (e) => {
    e.preventDefault();
    search();
  });
  return form;
}

function showPicker(box, on) {
  if (on && !box.firstChild) {
    box.append(placePicker(() => box.replaceChildren()));
    box.querySelector("input").focus();
  } else if (!on && box.firstChild) {
    box.replaceChildren();
  }
}

// ---- settings ------------------------------------------------------------

const patch = (p) => invoke("update", { patch: p });

function range(input, send) {
  const output = input.closest("label").querySelector("output");
  let quietUntil = 0;
  const paint = () => {
    input.style.setProperty("--fill", `${input.value}%`);
    output.textContent = `${input.value}%`;
  };
  input.addEventListener("input", () => {
    quietUntil = performance.now() + 900;
    paint();
    send(Number(input.value));
  });
  return (v) => {
    if (performance.now() < quietUntil) return;
    input.value = v;
    paint();
  };
}
const showDay = range($("day-level"), (day) => patch({ day }));
const showNight = range($("night-level"), (night) => patch({ night }));

function drawSettings() {
  const { auto, restore, style } = state;
  document.querySelector(`#styles [value="${style}"]`).checked = true;
  $("change-place").textContent = auto.place ?? "Choose";
  $("use-weather").checked = auto.use_weather;
  $("restore").checked = restore;
  showDay(auto.day);
  showNight(auto.night);
}

function view(settings) {
  $("home").hidden = settings;
  $("settings").hidden = !settings;
  $("settings-place").replaceChildren();
  curtain();
}

/** The painting only moves while someone can see it. */
function curtain() {
  if (painted() && visible && !$("home").hidden) painting?.open();
  else painting?.close();
}

$("styles").addEventListener("change", (e) => patch({ style: e.target.value }));
$("auto-on").addEventListener("change", (e) => patch({ on: e.target.checked }));
$("use-weather").addEventListener("change", (e) => patch({ use_weather: e.target.checked }));
$("restore").addEventListener("change", (e) => patch({ restore: e.target.checked }));
$("reset-trims").addEventListener("click", () => invoke("reset_trims"));
$("rescan").addEventListener("click", () => invoke("rescan"));
$("quit").addEventListener("click", () => invoke("quit"));
$("back").addEventListener("click", () => view(false));
$("change-place").addEventListener("click", () => {
  const box = $("settings-place");
  showPicker(box, !box.firstChild);
});
$("open-settings").addEventListener("click", async () => {
  view(true);
  $("login").checked = await invoke("launch_at_login", { on: null }).catch(() => false);
});
$("login").addEventListener("change", async (e) => {
  const wanted = e.target.checked;
  e.target.checked = await invoke("launch_at_login", { on: wanted }).catch(() => !wanted);
});
addEventListener("keydown", (e) => {
  if (e.key !== "Escape") return;
  if ($("settings").hidden) invoke("hide");
  else view(false);
});
addEventListener("contextmenu", (e) => e.preventDefault());

// ---- start ---------------------------------------------------------------

function draw(next) {
  const restyled = state?.style !== next.style;
  state = next;
  document.documentElement.dataset.style = state.style;
  drawSky();
  drawDisplays();
  drawSettings();
  if (restyled) {
    for (const d of state.displays) if (lit(d)) light(d.key, levelNow(d));
    curtain();
  }
}

// The window is exactly as large as its content.
let height = 0;
new ResizeObserver(() => {
  const h = Math.ceil($("panel").getBoundingClientRect().height);
  if (h && h !== height) invoke("fit", { height: (height = h) });
}).observe($("panel"));

// The system can resize it too, for example on a screen with other scaling.
// Then ask again, a few times at most. Less tall is fine: that is a small
// screen, and the page scrolls.
let refits = 0;
addEventListener("resize", () => {
  const wrong = Math.abs(innerWidth - WIDTH) > 1 || innerHeight > height + 2;
  if (!wrong) refits = 0;
  else if (height && refits++ < 4) setTimeout(() => invoke("fit", { height }), 60);
});

await listen("state", (e) => draw(e.payload));
await listen("visible", (e) => {
  visible = e.payload;
  refits = 0;
  if (visible) view(false);
  else curtain();
});
draw(await invoke("state"));
