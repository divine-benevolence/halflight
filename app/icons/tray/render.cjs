// Draws the tray icons other than Halflight's own, in the two forms they need:
// black on nothing for the Mac, which colours them itself, and yellow on a dark
// tile for Windows. The shapes are the ones in the settings page.
//     npm install --no-save playwright && node app/icons/tray/render.cjs
const { chromium } = require("playwright");
const fs = require("fs");
const path = require("path");

(async () => {
  const page = fs.readFileSync(path.join(__dirname, "../../ui/index.html"), "utf8");
  const browser = await chromium.launch();
  const draw = async (name, size, svg) => {
    const tab = await browser.newPage({ viewport: { width: size, height: size } });
    await tab.setContent(`<style>*{margin:0}svg{display:block;width:${size}px;height:${size}px}</style>${svg}`);
    await tab.screenshot({ path: path.join(__dirname, `${name}.png`), omitBackground: true });
    await tab.close();
  };
  for (const [, name, shape] of page.matchAll(/name="icon" value="(\w+)"[^]*?<svg[^>]*>([^]*?)<\/svg>/g)) {
    if (name === "halflight") continue;
    const svg = (box, color, tile = "") => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="${box}" color="${color}">${tile}${shape}</svg>`;
    await draw(`${name}-template`, 44, svg("0 0 22 22", "#000"));
    await draw(`${name}-color`, 64, svg("0 0 22 22", "#ffd60a", '<rect width="22" height="22" rx="5" fill="#111"/>'));
  }
  await browser.close();
})();
