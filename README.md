# Halflight

Brightness for every display, in the menu bar on a Mac and in the tray on Windows.

<img src="docs/painted-day.png" width="270" alt="The painted style by day: a house with three windows, one per display, each with its blind raised to the display's brightness"> <img src="docs/painted-night.png" width="270" alt="The same house at night, with lamplight on the lawn"> <img src="docs/plain.png" width="270" alt="The plain style: one yellow bar with a large number for each display">

Every display is a window of the house. Raise the blind and the display gets brighter; the lantern on the rope moves them all. Displays that stand above each other become storeys. If you'd rather have plain bars, choose that style in Settings.

- **It moves the real backlight.** Halflight never puts a dark layer over the picture. If a display can't be controlled, it says so and tells you why.
- **It finds displays quickly.** A display is listed as soon as the system knows about it, and is asked again for a few seconds if it is still waking up.
- **It stays responsive.** Each display is driven separately, so a slow one never holds up the others.
- **It remembers.** Plug a monitor back in and it returns to the level you last chose.
- **It can follow the sky**, if you want. Pick your city and brightness follows its sun and clouds, and so does the picture. Change one display and it keeps the difference from then on. Drag the sky to see how the rest of the day will go.

> [!NOTE]
> This is an early version. It is tested on Windows and macOS build machines with simulated monitors, and still needs time on real ones.

## Install

There is no release yet. Open the newest successful run on the [Actions page](https://github.com/divine-benevolence/halflight/actions), and download `halflight-mac` or `halflight-windows` at the bottom of it (you need to be signed in to GitHub).

The builds are not signed, so both systems warn you the first time:

- **Mac** (Apple silicon, macOS 13 or later): drag Halflight to Applications and open it once. Then go to System Settings → Privacy & Security and choose Open Anyway.
- **Windows** 10 or 11: in the SmartScreen window choose More info → Run anyway.

## If a display can't be controlled

| What to check | Why |
|---|---|
| DDC/CI in the monitor's own menu | Many monitors let you turn it off, and some ship that way |
| The cable goes straight to the computer | Many docks, hubs, KVM switches and adapters pass the picture but not the commands |
| DisplayLink docks on a Mac | They have no line for brightness commands at all |
| HDR, eco and dynamic contrast modes | They often lock the brightness |
| Intel Macs | Only the built-in display works |

Still stuck? Run the doctor and [open an issue](https://github.com/divine-benevolence/halflight/issues/new) with what it prints. It only reads.

```bash
cargo run --release -p halflight-platform --bin halflight-doctor
```

## Privacy

Nothing leaves your computer unless you turn on Follow the sky. Then the name you type goes to [Open-Meteo](https://open-meteo.com/) to find your city, and with weather on, its position rounded to about 11 km goes there once an hour.

## How it works

| Where | What |
|---|---|
| [`crates/core`](crates/core) | The engine: one thread per display, retries, memory, the daylight model, weather |
| [`crates/platform`](crates/platform) | Windows (DDC/CI and WMI) and macOS (DDC/CI and the system's own brightness call) |
| [`app`](app) | The tray icon and the panel, built with [Tauri](https://tauri.app/). The painting is in [`painted.js`](app/ui/painted.js) |

Detection tends to fail in other tools because they read a monitor's capability list first, which takes seconds and is often malformed. Halflight skips it and asks the one question that matters: what is your brightness?

## Develop

You need [Rust](https://rustup.rs/), and on Linux the [Tauri system packages](https://tauri.app/start/prerequisites/). Linux runs with simulated displays only.

```bash
cargo run -p halflight
```

Set `HALFLIGHT_SIM=1` to work on the panel with pretend monitors, and run the tests with:

```bash
cargo test --workspace
```

## Licence

[MIT](LICENSE). The typefaces, [Klee One](https://github.com/fontworks-fonts/Klee) and [Geologica](https://github.com/monokromskriftforlag/geologisk), are under the SIL Open Font License; their licences are in [`app/ui/fonts`](app/ui/fonts).
