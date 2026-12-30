// Drives the panel page in a real browser, with a stand-in for the Rust side.
//     npm install --no-save playwright && node tests/panel.cjs
const { chromium } = require("playwright");
const fs = require("fs");
const http = require("http");
const path = require("path");

const UI = path.join(__dirname, "../app/ui");
const TYPES = { ".html": "text/html", ".css": "text/css", ".js": "text/javascript", ".woff2": "font/woff2" };
const other = (style) => (style === "plain" ? "painted" : "plain");

const sun = Array.from({ length: 97 }, (_, q) => 60 * Math.sin(((q / 4 - 7) / 12) * Math.PI));
const levels = sun.map((e) => Math.round(25 + 60 * Math.max(0, Math.min(1, (e + 6) / 30))));
const display = (key, x, level, more) => ({
  key, name: `Monitor ${key}`, kind: "external", bounds: { x, y: 0, w: 2560, h: 1440 },
  status: "ready", level, note: null, trim: 0, switching: false, ...more,
});
const world = (style, displays) => ({
  scanned: true, restore: true, style, displays, icon: "halflight", color: "#ffd60a", can_switch: true, off_explained: false,
  auto: {
    on: true, use_weather: true, day: 85, night: 25, place: "Singapore", level: 64, sky: "Rain", sky_failed: false,
    today: { levels, sun, sky: sun.map(() => ({ cloud: 30, code: 2, label: "Partly cloudy" })), now: 0.5, sunrise: "07:00", sunset: "19:00" },
  },
});
const three = () => [display("A", 0, 62), display("B", 2560, 45, { trim: -0.5 }), display("C", 5120, 88)];
const withBroken = () => [...three().slice(0, 2), display("P", 5120, null, { status: "unsupported", note: "No way to control this display." })];

let failures = 0;
function check(name, ok, detail = "") {
  if (!ok) failures++;
  console.log(`${ok ? "ok  " : "FAIL"} ${name}${ok ? "" : ` ${detail}`}`);
}

async function main() {
  const server = http
    .createServer((q, r) => {
      const file = path.join(UI, q.url === "/" ? "index.html" : q.url);
      if (!fs.existsSync(file)) return r.writeHead(404).end();
      r.writeHead(200, { "content-type": TYPES[path.extname(file)] ?? "text/plain" }).end(fs.readFileSync(file));
    })
    .listen(0);
  const browser = await chromium.launch({ args: ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"] });

  async function open(state) {
    const page = await browser.newPage({ viewport: { width: 380, height: 760 } });
    page.setDefaultTimeout(5000);
    page.on("pageerror", (e) => check("no errors on the page", false, e.message));
    await page.addInitScript((state) => {
      const calls = [];
      window.last = (name) => calls.filter((c) => c[0] === name).at(-1)?.[1];
      window.count = (name) => calls.filter((c) => c[0] === name).length;
      window.push = (s) => window.listeners.state({ payload: s });
      window.listeners = {};
      window.__TAURI__ = {
        core: {
          invoke: async (name, args) => {
            calls.push([name, args]);
            if (name === "state") return state;
            if (name === "launch_at_login") return args.on ?? false;
            if (name !== "search_place") return null;
            if (args.name === "offline") throw "no network";
            return args.name.startsWith("Sing") ? [{ detail: "", place: { name: "Singapore", lat: 1.3, lon: 103.8 } }] : [];
          },
        },
        event: { listen: async (name, f) => void (window.listeners[name] = f) },
      };
    }, state);
    await page.goto(`http://localhost:${server.address().port}/`);
    await page.waitForTimeout(300);
    return page;
  }

  /** Where everything is, so that two pages can be compared. */
  const layout = (page) =>
    page.evaluate(() =>
      Object.fromEntries(
        [...document.querySelectorAll("#panel, #home header, .pane, #caption, #all, #home footer")].map((e) => {
          const r = e.getBoundingClientRect();
          return [e.id || e.getAttribute("aria-label") || e.tagName, [r.x, r.y, r.width, r.height].map(Math.round).join(" ")];
        }),
      ),
    );

  for (const style of ["plain", "painted"]) {
    const t = (name) => `${style}: ${name}`;

    // Everything is on the panel, and nothing covers a neighbour.
    for (const [label, displays] of [["three displays", three()], ["a broken one", withBroken()], ["one", three().slice(0, 1)],
      ["four", [...three(), display("D", 7680, 50)]]]) {
      const page = await open(world(style, displays));
      const at = Object.entries(await layout(page)).map(([k, v]) => [k, v.split(" ").map(Number)]);
      const panel = at.find(([k]) => k === "panel")[1];
      const panes = at.filter(([k]) => k.startsWith("Monitor"));
      const outside = at.filter(([k, [x, y, w, h]]) => k !== "HEADER" && (x < 0 || y < 0 || x + w > panel[2] || y + h > panel[3]));
      const overlaps = panes.flatMap(([a, p], i) =>
        panes.slice(i + 1).filter(([, q]) => p[0] < q[0] + q[2] && q[0] < p[0] + p[2] && p[1] < q[1] + q[3] && q[1] < p[1] + p[3]).map(([b]) => a + "/" + b));
      check(t(`${label}: all on the panel`), panes.length === displays.length && !outside.length, JSON.stringify(outside));
      check(t(`${label}: none overlap`), !overlaps.length, overlaps.join());
      await page.close();
    }

    // Switching styles must end up exactly like starting in that style.
    {
      const fresh = await open(world(style, withBroken()));
      const switched = await open(world(other(style), withBroken()));
      await switched.evaluate((s) => push(s), world(style, withBroken()));
      await switched.waitForTimeout(300);
      const [a, b] = [JSON.stringify(await layout(fresh)), JSON.stringify(await layout(switched))];
      check(t("looks the same after switching to it"), a === b, `\n  fresh    ${a}\n  switched ${b}`);
      await fresh.close();
      await switched.close();
    }

    // The painting covers the whole panel and is not stretched, whatever
    // happened before: a switch, a trip to Settings, a display more or less.
    if (style === "painted") {
      const page = await open(world("plain", three()));
      const covers = async (label) => {
        await page.waitForTimeout(700);
        const [panel, picture, ratio] = await page.evaluate(() => {
          const c = document.getElementById("picture");
          const size = (e) => [e.getBoundingClientRect().width, e.getBoundingClientRect().height].map(Math.round);
          return [size(document.getElementById("panel")), size(c), c.width / c.height];
        });
        const ok = panel.join() === picture.join() && Math.abs(ratio - picture[0] / picture[1]) < 0.01;
        check(t(`the picture fits ${label}`), ok, JSON.stringify([panel, picture, ratio]));
      };
      await page.evaluate((s) => push(s), world("painted", three()));
      await covers("after switching to it");
      await page.evaluate((s) => push(s), world("painted", withBroken()));
      await covers("when a note appears");
      await page.evaluate((s) => push(s), world("painted", three().slice(0, 1)));
      await covers("with one display left");
      await page.click("#open-settings");
      await page.evaluate((s) => push(s), world("plain", three()));
      await page.evaluate((s) => push(s), world("painted", three()));
      await page.keyboard.press("Escape");
      await covers("after changing it in Settings");
      await page.close();
    }

    // A window of the wrong size asks to be put right.
    {
      const page = await open(world(style, three()));
      const asked = await page.evaluate(() => count("fit"));
      await page.setViewportSize({ width: 475, height: 900 });
      await page.waitForTimeout(300);
      check(t("a wrong window size is corrected"), (await page.evaluate(() => count("fit"))) > asked);
      await page.close();
    }

    const state = world(style, withBroken());
    const page = await open(state);
    const b = page.locator('.pane[aria-label="Monitor B"]');
    const box = await b.boundingBox();
    const at = (v) => (style === "painted" ? [box.x + 20, box.y + box.height * (1 - v)] : [box.x + box.width * v, box.y + 20]);

    await page.mouse.move(...at(0.5));
    await page.mouse.down();
    await page.mouse.move(...at(0.2), { steps: 6 });
    await page.waitForTimeout(150);
    const sent = await page.evaluate(() => last("set_level"));
    check(t("dragging sends the level"), sent?.key === "B" && Math.abs(sent.level - 20) <= 1, JSON.stringify(sent));

    const news = structuredClone(state);
    news.displays[0].level = 11;
    news.displays[1].level = 99;
    await page.evaluate((s) => push(s), news);
    check(t("an old reading does not pull a held bar"), +(await b.getAttribute("aria-valuenow")) <= 21);
    check(t("the others follow"), (await page.locator('.pane[aria-label="Monitor A"]').getAttribute("aria-valuenow")) === "11");
    await page.mouse.up();
    await page.waitForTimeout(1000);
    await page.evaluate((s) => push(s), news);
    check(t("it follows again after letting go"), (await b.getAttribute("aria-valuenow")) === "99");
    await b.focus();
    await page.keyboard.press("ArrowDown");
    await page.waitForTimeout(150);
    check(t("arrow keys work"), (await page.evaluate(() => last("set_level"))).level === 98);

    const broken = await page.locator('.pane[aria-label="Monitor P"]').boundingBox();
    const before = await page.evaluate(() => count("set_level"));
    await page.mouse.click(broken.x + 30, broken.y + 20);
    await page.waitForTimeout(100);
    check(t("a broken display takes no input"), (await page.evaluate(() => count("set_level"))) === before);
    check(t("and says why"), (await page.locator("#caption").textContent()).includes("No way"));

    const all = await page.locator("#all").boundingBox();
    await page.mouse.click(style === "painted" ? 58 + 244 * 0.3 : all.x + all.width * 0.3, all.y + all.height / 2);
    await page.waitForTimeout(150);
    check(t("all displays"), Math.abs((await page.evaluate(() => last("set_all")))?.level - 30) <= 1);
    await page.waitForTimeout(950);

    const sky = await page.locator("#sky").boundingBox();
    const y = style === "painted" ? 110 : sky.y + 20;
    const writes = await page.evaluate(() => count("set_level") + count("set_all"));
    await page.mouse.move(200, y);
    await page.mouse.down();
    await page.mouse.move(12, y, { steps: 4 });
    await page.waitForTimeout(200);
    const figure = page.locator('.pane[aria-label="Monitor B"] .over b');
    check(t("looking ahead shows the learned level"), (await figure.textContent()) === "13", await figure.textContent());
    await page.mouse.up();
    await page.waitForTimeout(200);
    const after = await page.evaluate(() => count("set_level") + count("set_all"));
    check(t("and sends nothing"), after === writes && (await figure.textContent()) !== "13");

    await page.click("#open-settings");
    await page.click(`#styles label:has([value=${other(style)}])`);
    check(t("choosing a style"), (await page.evaluate(() => last("update"))).patch.style === other(style));
    await page.keyboard.press("Escape");
    check(t("Escape leaves the settings"), await page.locator("#home").isVisible());

    // Turning displays off and on: explained once, then done at once.
    {
      const page = await open(world(style, three()));
      const power = (name) => page.locator(".slot", { has: page.locator(`.pane[aria-label^="Monitor ${name}"]`) }).locator(".power");
      const asked = () => page.evaluate(() => last("set_power"));
      const inside = async () => {
        await page.waitForTimeout(100);
        const [p, w] = [await page.locator("#panel").boundingBox(), await page.locator("#warning").boundingBox()];
        return w.x >= p.x && w.y >= p.y && w.x + w.width <= p.x + p.width && w.y + w.height <= p.y + p.height;
      };
      await power("A").click();
      check(t("the risks are explained first"), (await page.locator("#warning").count()) === 1 && !(await asked()));
      check(t("the warning fits on the panel"), await inside());
      await page.keyboard.press("Escape");
      await power("C").click();
      check(t("also for the last display"), (await page.locator("#warning strong").textContent()).includes("Monitor C") && (await inside()));
      await page.keyboard.press("Escape");
      check(t("Escape closes only the warning"), !(await page.locator("#warning").count()) && !(await page.evaluate(() => count("hide"))));
      await power("C").click();
      await page.click("#warning-yes");
      check(t("then it turns off"), JSON.stringify(await asked()) === '{"key":"C","on":false}');
      check(t("and that was the only warning"), (await page.evaluate(() => last("update"))).patch.off_explained === true);

      const dark = world(style, [...three().slice(0, 2), display("C", 5120, null, { status: "off" })]);
      dark.off_explained = true;
      await page.evaluate((s) => push(s), dark);
      check(t("a display that is off stays listed"), (await page.locator('.pane[aria-label="Monitor C, off"]').count()) === 1);
      await power("C").click();
      check(t("and can be turned on"), JSON.stringify(await asked()) === '{"key":"C","on":true}');
      await power("B").click();
      check(t("no second warning"), !(await page.locator("#warning").count()) && (await asked()).key === "B");
      dark.displays[1] = display("B", 2560, null, { status: "off" });
      await page.evaluate((s) => push(s), dark);
      check(t("the last one has no button"), !(await power("A").isVisible()) && (await power("B").isVisible()));
      await page.evaluate((s) => push(s), { ...world(style, three()), can_switch: false });
      check(t("no buttons where it isn't possible"), !(await page.locator(".power:visible").count()));
      await page.close();
    }

    // Icon and colour.
    {
      const page = await open(world(style, three()));
      await page.click("#open-settings");
      await page.click('#icons label:has([value="moon"])');
      check(t("choosing an icon"), (await page.evaluate(() => last("update"))).patch.icon === "moon");
      if (style === "plain") {
        await page.click('#colors label:has([value="#4da3ff"])');
        check(t("choosing a colour"), (await page.evaluate(() => last("update"))).patch.color === "#4da3ff");
        await page.locator("#hue input").fill("240");
        check(t("any other colour"), /^#[0-9a-f]{6}$/.test((await page.evaluate(() => last("update"))).patch.color));
        await page.waitForTimeout(950);
        const bar = () => page.evaluate(() => {
          const s = getComputedStyle(document.querySelector(".face.under"));
          return [s.backgroundColor, s.color].join(" ");
        });
        await page.evaluate((s) => push(s), { ...world(style, three()), color: "#4da3ff" });
        check(t("the bars take the colour"), (await bar()) === "rgb(77, 163, 255) rgb(17, 17, 17)", await bar());
        await page.evaluate((s) => push(s), { ...world(style, three()), color: "#1a1a80" });
        check(t("and stay readable when it is dark"), (await bar()).endsWith("rgb(255, 255, 255)"), await bar());
      }
      await page.close();
    }

    const nowhere = structuredClone(state);
    Object.assign(nowhere.auto, { place: null, level: null, today: null });
    await page.evaluate((s) => push(s), nowhere);
    await page.keyboard.type("offline");
    await page.waitForTimeout(450);
    check(t("no internet is explained"), (await page.locator(".place p").textContent()).includes("internet"));
    await page.fill(".place input", "Sing");
    await page.waitForTimeout(450);
    await page.click(".place li button");
    check(t("choosing a city"), (await page.evaluate(() => last("update"))).patch.place?.name === "Singapore");
    await page.close();
  }

  await browser.close();
  server.close();
  console.log(failures ? `${failures} failed` : "all fine");
  process.exitCode = failures ? 1 : 0;
}

main();
