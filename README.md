<p align="center">
  <img src="docs/hero.png" alt="Halflight. The first half of the name is heavy black type on yellow, the second half thin white type on black" width="100%">
</p>

<h1 align="center"><img src="docs/logos/halflight.svg" width="40" height="40" alt="" align="center">&nbsp; Halflight</h1>

<p align="center">Brightness for every display, in the menu bar on a Mac and in the tray on Windows.</p>

<p align="center"><a href="docs/guide.md"><b>New here? Follow the step-by-step guide</b></a></p>

## What's new

<img src="docs/guide/turn-off.png" width="270" align="right" alt="Three displays, each with a power button next to its bar. The third is off">

### Turn monitors off, and back on

Not using one of your monitors? Click the power button next to its brightness bar. The monitor goes to sleep and **saves power**, and its windows move to your other displays. Click again and it's back, at the brightness you left it.

- **One click each way,** for each monitor on its own. No reaching for buttons or cables.
- **You're never left in the dark.** The last display stays on, and quitting Halflight turns them all back on.
- **On Windows, and on Macs with Apple silicon.**

[How it works, and what to do if a monitor doesn't wake up](#turning-displays-off)

**Also new in 0.2.0:** choose the colour of the bars, and the icon in the menu bar.

<br clear="right">

## Contents

- [What's new](#whats-new)
- [Step-by-step guide](docs/guide.md)
- [What it does](#what-it-does)
- [Install](#install)
  - [Option 1: Download a file](#option-1-download-a-file)
  - [Option 2: Use the command line](#option-2-use-the-command-line)
- [If a display can't be controlled](#if-a-display-cant-be-controlled)
- [Turning displays off](#turning-displays-off)
- [Privacy](#privacy)
- [How it works](#how-it-works)
- [Develop](#develop)
- [Licence](#licence)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/plain-dark.png">
  <img src="docs/plain.png" width="270" alt="The plain style: one yellow bar with a large number for each display">
</picture>
<img src="docs/painted-day.png" width="270" alt="The painted style by day: a house with three windows, one per display, each with its blind raised to the display's brightness"> <img src="docs/painted-night.png" width="270" alt="The same house at night, with lamplight on the lawn">

Drag a bar and that display gets brighter. For something with more weather in it, choose the painted style in Settings: every display is a window of a house, and you raise the blinds. Displays that stand above each other become storeys.

## What it does

- **It moves the real backlight.** Halflight never puts a dark layer over the picture. If a display can't be controlled, it says so and tells you why.
- **It finds displays quickly.** A display is listed as soon as the system knows about it, and is asked again for a few seconds if it is still waking up.
- **It stays responsive.** Each display is driven separately, so a slow one never holds up the others.
- **It turns displays off.** Not using a monitor right now? The button next to its bar switches it off, and on again.
- **It remembers.** Plug a monitor back in and it returns to the level you last chose.
- **It can follow the sky**, if you want. Pick your city and brightness follows its sun and clouds, and so does the sky in the painted style. Change one display and it keeps the difference from then on. Drag the graph, or the painted sky, to see how the rest of the day will go.
- **It looks how you like.** Pick the colour of the bars and the icon in the menu bar: Halflight's own, a sun, a moon, a bulb and more.

## Install

There are two ways, and both give you the same app. The [step-by-step guide](docs/guide.md) walks you through either, and through everything after it.

| | Good if you |
| --- | --- |
| [**Option 1: Download a file**](#option-1-download-a-file) | want to click through it once |
| [**Option 2: Use the command line**](#option-2-use-the-command-line) | want to install and update by typing |

### Option 1: Download a file

<table>
  <tr>
    <td width="33%" align="center">
      <br>
      <a href="https://github.com/divine-benevolence/halflight/releases/latest/download/Halflight-mac.dmg"><picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/logos/apple-dark.svg">
        <img src="docs/logos/apple.svg" width="96" height="96" alt="Download for Mac">
      </picture></a>
      <h3>Mac</h3>
      <a href="https://github.com/divine-benevolence/halflight/releases/latest/download/Halflight-mac.dmg"><b>Download&nbsp;.dmg</b></a>
    </td>
    <td width="33%" align="center">
      <br>
      <a href="https://github.com/divine-benevolence/halflight/releases/latest/download/Halflight-windows.exe"><img src="docs/logos/windows.svg" width="96" height="96" alt="Download for Windows"></a>
      <h3>Windows</h3>
      <a href="https://github.com/divine-benevolence/halflight/releases/latest/download/Halflight-windows.exe"><b>Download&nbsp;.exe</b></a>
    </td>
    <td width="33%" align="center">
      <br>
      <img src="docs/logos/ubuntu.svg" width="96" height="96" alt="Ubuntu">
      <h3>Ubuntu</h3>
      <i>Coming soon</i>
    </td>
  </tr>
  <tr>
    <td align="center">macOS 13 or later. External displays need Apple silicon</td>
    <td align="center">Windows 10 or 11, 64-bit</td>
    <td align="center">Brightness control for Linux is on its way</td>
  </tr>
</table>

**On a Mac**

1. Open the download and drag Halflight to Applications.
2. Open Halflight. macOS blocks it the first time, because Apple hasn't checked this app.
3. Go to System Settings > Privacy & Security, scroll down and click **Open Anyway**.

Look for the half-filled square in the menu bar. You can choose another icon in Settings.

**On Windows**

1. Open the download. Windows may say it protected your PC, because the app isn't signed: click **More info**, then **Run anyway**.
2. Follow the installer. It needs no administrator rights.

Look for the yellow and black **H** in the tray, next to Wi-Fi and sound. Windows may tuck it behind the **^** arrow; drag it out to keep it in sight.

Can't run installers? [`Halflight-windows-portable.zip`](https://github.com/divine-benevolence/halflight/releases/latest/download/Halflight-windows-portable.zip) needs none: unpack it anywhere and open Halflight.

### Option 2: Use the command line

**On a Mac,** with [Homebrew](https://brew.sh):

```bash
brew tap divine-benevolence/halflight https://github.com/divine-benevolence/halflight
```

```bash
brew install --cask divine-benevolence/halflight/halflight
```

macOS still asks for **Open Anyway** the first time, as in option 1.

**On Windows,** with [Scoop](https://scoop.sh):

```powershell
scoop bucket add halflight https://github.com/divine-benevolence/halflight
```

```powershell
scoop install halflight/halflight
```

**From source,** with Rust. This is the only way that needs Rust: the downloads, Homebrew and Scoop work without it. An app you build yourself isn't blocked by macOS or Windows.

First check whether you have Rust. The command is the same everywhere:

| System | Where to type it |
| --- | --- |
| Mac | Terminal |
| Windows | PowerShell |
| Ubuntu | Terminal |

```bash
cargo --version
```

If it prints a version, such as `cargo 1.90.0`, you have it. If the command isn't found, install Rust from [rustup.rs](https://rustup.rs/), open a new window and check again. Rust also needs your system's build tools: `xcode-select --install` on a Mac, or the C++ build tools that the Rust installer offers on Windows.

Then build and install Halflight, which takes a few minutes, and start it with `halflight`:

```bash
cargo install --git https://github.com/divine-benevolence/halflight halflight
```

On Ubuntu it runs with simulated displays only for now, and needs the [Tauri system packages](https://tauri.app/start/prerequisites/).

**To update or remove it**

| | Update | Remove |
| --- | --- | --- |
| Homebrew | `brew upgrade --cask halflight` | `brew uninstall --cask halflight` |
| Scoop | `scoop update halflight` | `scoop uninstall halflight` |
| Rust | the install command again | `cargo uninstall halflight` |

> [!NOTE]
> This is an early version. Every build is installed and started on a Windows and a Mac machine with simulated displays, but it still needs time on real monitors.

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

## Turning displays off

The button next to a bar takes that display off the desktop. It gets no signal and goes to sleep, as if you had unplugged it, and its windows move to your other displays.

| Good to know | |
|---|---|
| You can't end up in the dark | The last display that's on has no off button. If you unplug it or close the lid, the others turn on |
| It isn't permanent | Displays come back when you quit Halflight, or the next time it starts if it was stopped by force |
| A monitor doesn't wake up | Some are slow, or need their power button. Unplugging the cable and plugging it in again helps with the rest |
| You can't see the panel | Right-click the icon and choose **Turn all displays on** |
| On a Mac | It needs Apple silicon, and uses a function that Apple hasn't documented, so a future macOS could break it |

Halflight doesn't use the monitor's own power command (DDC/CI), because some monitors stop listening once they are asleep and couldn't be woken again.

## Privacy

Nothing leaves your computer unless you turn on Follow the sky. Then the name you type goes to [Open-Meteo](https://open-meteo.com/) to find your city, and with weather on, its position rounded to about 11 km goes there once an hour.

## How it works

| Where | What |
|---|---|
| [`crates/core`](crates/core) | The engine: one thread per display, retries, memory, the daylight model, weather |
| [`crates/platform`](crates/platform) | Windows (DDC/CI and WMI) and macOS (DDC/CI and the system's own brightness call), and turning displays off and on |
| [`app`](app) | The tray icon and the panel, built with [Tauri](https://tauri.app/). The painting is in [`painted.js`](app/ui/painted.js) |

Detection tends to fail in other tools because they read a monitor's capability list first, which takes seconds and is often malformed. Halflight skips it and asks the one question that matters: what is your brightness?

## Develop

You need Rust ([how to check](#option-2-use-the-command-line)), and on Linux the [Tauri system packages](https://tauri.app/start/prerequisites/). Linux runs with simulated displays only.

```bash
cargo run -p halflight
```

Set `HALFLIGHT_SIM=1` to work on the panel with pretend monitors, and run the tests with:

```bash
cargo test --workspace
```

## Licence

[MIT](LICENSE). The typefaces, [Klee One](https://github.com/fontworks-fonts/Klee) and [Geologica](https://github.com/monokromskriftforlag/geologisk), are under the SIL Open Font License; their licences are in [`app/ui/fonts`](app/ui/fonts).
