const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const $ = (id) => document.getElementById(id);
const clone = (id) => $(id).content.firstElementChild.cloneNode(true);
const ALL = Symbol("all displays");

let state = null;

// ---- sliders -------------------------------------------------------------

/**
 * Wires a labelled range input. `send` gets at most one value per frame while
 * dragging. `show` updates it from outside, except while the user holds it:
 * a reading that is a moment old must not pull the handle back.
 */
function slider(label, send) {
  const input = label.querySelector("input");
  const output = label.querySelector("output");
  let held = false;
  let quietUntil = 0;
  let queued = false;

  const paint = () => {
    const v = Number(input.value);
    // The handle is 10px wide, so its centre runs from 5px to width - 5px.
    input.style.setProperty("--fill", `calc(${v / 100} * (100% - 10px) + 5px)`);
    output.textContent = `${v}%`;
  };
  const changed = () => {
    quietUntil = performance.now() + 900;
    paint();
    if (queued) return;
    queued = true;
    requestAnimationFrame(() => {
      queued = false;
      send(Number(input.value));
    });
  };

  input.addEventListener("pointerdown", () => (held = true));
  for (const end of ["pointerup", "pointercancel", "blur"]) input.addEventListener(end, () => (held = false));
  input.addEventListener("input", changed);
  input.addEventListener(
    "wheel",
    (e) => {
      e.preventDefault();
      const before = input.value;
      input.value = Number(before) - Math.sign(e.deltaY || -e.deltaX) * 2;
      if (input.value !== before) changed();
    },
    { passive: false },
  );
  paint();

  return {
    get busy() {
      return held || performance.now() < quietUntil;
    },
    show(v) {
      if (this.busy) return;
      input.value = v;
      paint();
    },
  };
}

// ---- displays ------------------------------------------------------------

const rows = new Map();

function row(key) {
  if (!rows.has(key)) {
    const el = clone("display-template");
    const send = key === ALL ? (level) => invoke("set_all", { level }) : (level) => invoke("set_level", { key, level });
    if (key === ALL) el.classList.add("all");
    rows.set(key, { el, slider: slider(el.querySelector(".slider"), send) });
  }
  return rows.get(key);
}

function fill(key, name, level, note, waiting = false) {
  const r = row(key);
  const usable = level !== null;
  r.el.querySelector(".name").textContent = name;
  r.el.querySelector(".name").title = name;
  r.el.querySelector("input").hidden = !usable;
  r.el.querySelector("output").hidden = !usable;
  const p = r.el.querySelector(".note");
  p.hidden = !note;
  p.textContent = note ?? "";
  r.el.classList.toggle("waiting", waiting);
  if (usable) r.slider.show(level);
  return r.el;
}

function drawDisplays() {
  const { displays, scanned } = state;
  const usable = displays.filter((d) => d.status !== "unsupported" && d.level !== null);
  const list = displays.map((d) => {
    const waiting = d.status === "connecting";
    const note = d.note ?? (waiting && d.level === null ? "Waiting for it to answer…" : null);
    return fill(d.key, d.name, d.status === "unsupported" ? null : d.level, note, waiting);
  });
  if (usable.length > 1) {
    const mean = Math.round(usable.reduce((sum, d) => sum + d.level, 0) / usable.length);
    // While one display is being dragged the average may follow, and while
    // the average is dragged the others may.
    list.unshift(fill(ALL, "All displays", mean, null));
  }
  if (!list.length) {
    const p = document.createElement("p");
    p.className = "note";
    p.textContent = scanned ? "No displays found. If one is connected, look again." : "Looking for displays…";
    list.push(p);
  }
  const box = $("displays");
  // Replacing nodes would end a drag, so only touch the list when it changed.
  if (list.length !== box.children.length || list.some((el, i) => box.children[i] !== el)) box.replaceChildren(...list);
  for (const key of rows.keys()) {
    if (key !== ALL && !displays.some((d) => d.key === key)) rows.delete(key);
  }
}

// ---- choosing a city -----------------------------------------------------

function placePicker(done) {
  const form = clone("place-template");
  const [input, list, note] = [form.querySelector("input"), form.querySelector("ul"), form.querySelector(".note")];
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

// ---- automatic -----------------------------------------------------------

const clock = (part) => {
  const minutes = Math.round(part * 1440) % 1440;
  return `${String(Math.floor(minutes / 60)).padStart(2, "0")}:${String(minutes % 60).padStart(2, "0")}`;
};
const partOfDay = (hhmm) => {
  const [h, m] = hhmm.split(":").map(Number);
  return (h * 60 + m) / 1440;
};

function drawAuto() {
  const { auto } = state;
  $("auto-on").checked = auto.on;
  showPicker($("auto-place"), auto.on && !auto.place);
  const live = auto.on && auto.place;
  $("auto-sub").textContent = !auto.on
    ? "Adjust to the time of day and the weather"
    : !auto.place
      ? "Pick your city to start"
      : [auto.place, auto.sky ?? (auto.sky_failed ? "weather unavailable, using the sun only" : null), `${auto.level}%`]
          .filter(Boolean)
          .join(" · ");
  $("day").hidden = !live;
  if (live) drawDay(auto.today, auto.level);
}

function drawDay({ levels, now, sunrise, sunset }, level) {
  const last = levels.length - 1;
  const y = (v) => 100 - v;
  const line = levels.map((v, i) => `${i ? "L" : "M"}${i} ${y(v)}`).join("");
  const svg = $("graph");
  svg.setAttribute("viewBox", `0 0 ${last} 100`);
  svg.setAttribute(
    "aria-label",
    `Brightness today: from ${Math.min(...levels)}% to ${Math.max(...levels)}%, now ${level}%.` +
      (sunrise && sunset ? ` Sunrise ${sunrise}, sunset ${sunset}.` : ""),
  );
  if (!svg.firstChild) {
    svg.innerHTML = '<path class="area"/><path class="curve"/><path class="cursor" visibility="hidden"/>';
  }
  svg.querySelector(".area").setAttribute("d", `${line}V100H0Z`);
  svg.querySelector(".curve").setAttribute("d", line);
  const dot = $("now-dot");
  dot.style.left = `${now * 100}%`;
  dot.style.top = `${(y(level) / 100) * 56}px`;
  for (const [id, time, word] of [["sunrise", sunrise, "Sunrise"], ["sunset", sunset, "Sunset"]]) {
    $(id).textContent = time ? `${word} ${time}` : "";
    if (time) $(id).style.left = `clamp(40px, ${partOfDay(time) * 100}%, 100% - 40px)`;
  }
  svg.point = (i) => {
    const out = $("readout");
    const cursor = svg.querySelector(".cursor");
    svg.index = i;
    out.hidden = i === null;
    cursor.setAttribute("visibility", i === null ? "hidden" : "visible");
    if (i === null) return;
    cursor.setAttribute("d", `M${i} 0V100`);
    const value = document.createElement("b");
    value.textContent = `${levels[i]}%`;
    out.replaceChildren(value, ` at ${clock(i / last)}`);
    out.style.left = `clamp(44px, ${(i / last) * 100}%, 100% - 44px)`;
  };
  if (svg.index != null) svg.point(svg.index);
}

$("graph").addEventListener("pointermove", (e) => {
  const box = e.currentTarget.getBoundingClientRect();
  const last = state.auto.today.levels.length - 1;
  e.currentTarget.point(Math.max(0, Math.min(last, Math.round(((e.clientX - box.left) / box.width) * last))));
});
$("graph").addEventListener("keydown", (e) => {
  const step = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
  if (!step) return;
  const { levels, now } = state.auto.today;
  const last = levels.length - 1;
  const from = e.currentTarget.index ?? Math.round(now * last);
  e.currentTarget.point(Math.max(0, Math.min(last, from + step)));
});
for (const gone of ["pointerleave", "blur"]) $("graph").addEventListener(gone, (e) => e.currentTarget.point?.(null));

// ---- settings ------------------------------------------------------------

const patch = (p) => invoke("update", { patch: p });
const dayLevel = slider($("day-level").closest("label"), (day) => patch({ day }));
const nightLevel = slider($("night-level").closest("label"), (night) => patch({ night }));

function drawSettings() {
  const { auto, restore } = state;
  $("change-place").textContent = auto.place ?? "Choose a city";
  $("use-weather").checked = auto.use_weather;
  $("restore").checked = restore;
  dayLevel.show(auto.day);
  nightLevel.show(auto.night);
}

function view(settings) {
  $("home").hidden = settings;
  $("settings").hidden = !settings;
  $("settings-place").replaceChildren();
}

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
  state = next;
  drawDisplays();
  drawAuto();
  drawSettings();
}

// The window is exactly as tall as its content.
let height = 0;
new ResizeObserver(() => {
  const h = Math.ceil($("panel").getBoundingClientRect().height);
  if (h !== height) invoke("fit", { height: (height = h) });
}).observe($("panel"));

await listen("state", (e) => draw(e.payload));
draw(await invoke("state"));
