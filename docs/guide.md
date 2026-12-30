# Halflight, step by step

From nothing installed to brightness that follows the sky. The first four steps take about five minutes; the rest is optional.

1. [Install it](#1-install-it)
2. [Open it for the first time](#2-open-it-for-the-first-time)
3. [Find the icon](#3-find-the-icon)
4. [Set the brightness](#4-set-the-brightness)
5. [Turn a display off](#5-turn-a-display-off)
6. [Have it open every day](#6-have-it-open-every-day)
7. [Let it follow the sky](#7-let-it-follow-the-sky)
8. [Make it yours](#8-make-it-yours)
9. [If a display doesn't respond](#9-if-a-display-doesnt-respond)
10. [Update or remove it](#10-update-or-remove-it)

## 1. Install it

Pick one way. They all give you the same app.

| | Mac | Windows |
| --- | --- | --- |
| **Click** | [Download the .dmg](https://github.com/divine-benevolence/halflight/releases/latest/download/Halflight-mac.dmg), open it and drag Halflight to Applications | [Download the .exe](https://github.com/divine-benevolence/halflight/releases/latest/download/Halflight-windows.exe), open it and follow the installer |
| **Type** | [Homebrew](../README.md#option-2-use-the-command-line) | [Scoop](../README.md#option-2-use-the-command-line) |

## 2. Open it for the first time

Both systems are careful with apps they don't know. You do this once for each version.

**On a Mac**

1. Open Halflight from Applications. macOS says it can't check the app. Close that message.
2. Open System Settings > Privacy & Security and scroll down.
3. Next to the line about Halflight, click **Open Anyway** and confirm.

**On Windows**

1. If a blue window says Windows protected your PC, click **More info**.
2. Click **Run anyway**.

The panel opens by itself the first time.

## 3. Find the icon

Halflight has no window in the Dock or the taskbar. It lives next to the clock.

- **Mac:** a small half-filled square in the menu bar, at the top right.
- **Windows:** a yellow and black **H** in the tray, at the bottom right, near Wi-Fi and sound. If you don't see it, click the **^** arrow and drag the H out next to the clock, so that it stays in sight.

Click the icon to open the panel, and click anywhere else to close it. Right-click it to look for displays again or to quit.

## 4. Set the brightness

<img src="guide/first-look.png" width="300" align="right" alt="The panel with one yellow bar for each of three displays, and a thin one for all of them">

Every display has its own bar.

- **Drag a bar,** or click anywhere in it. The number is the brightness in percent.
- **Be precise:** scroll over a bar, or select it and use the arrow keys.
- **Change them together** with **All displays**. The differences between them stay.

Changed something with the buttons on the monitor? Open the panel and the bar catches up.

Halflight remembers each display. Unplug it, plug it in again, and it returns to the level you chose.

<br clear="right">

## 5. Turn a display off

<img src="guide/turn-off.png" width="300" align="right" alt="The third of three displays is off: it has no bar, only its name and a button to turn it on">

Click the power button next to a bar and that display goes dark. Its windows move to the others. Click the button again to turn it back on.

The first time, Halflight tells you what to expect:

- Some monitors take a while to wake up, or need their power button or their cable to come back.
- The last display that's on can't be turned off, and the others turn on if you unplug it.
- Quitting Halflight turns every display on.

Can't see the panel? Right-click the icon and choose **Turn all displays on**.

On a Mac this needs Apple silicon.

<br clear="right">

## 6. Have it open every day

1. Click **Settings** at the bottom of the panel.
2. Turn on **Open at login**.

## 7. Let it follow the sky

<img src="guide/city.png" width="300" align="right" alt="Choosing a city: Sing typed in, Singapore offered below">

Brightness can go up with the sun, and down in the evening or under clouds.

1. Turn on the switch next to **Follow the sky**.
2. Type your city and choose it from the list. This needs the internet.

That's it. A graph shows the plan for today, with a line at this moment.

<br clear="right">

<img src="guide/follow-the-sky.png" width="300" align="right" alt="Follow the sky turned on for Singapore, with a graph of today's brightness">

**Look ahead.** Drag along the graph to see what each display will do later. Your displays don't change while you look.

**Is one display too bright or too dim?** Drag its bar. Halflight keeps that difference from then on, at every hour.

**Too bright or too dim overall?** In Settings, change **At midday** and **At night**. To forget what it learned about single displays, press **Reset**.

**Only the sun, not the weather?** Turn off **Use the weather**.

<br clear="right">

## 8. Make it yours

<img src="guide/settings.png" width="300" align="right" alt="Settings, with the styles, the colours and the icons at the top">

Open **Settings** and pick a style at the top.

- **Plain:** coloured bars and large numbers.
- **Painted:** a house with a window for each display. Raise a blind to make that display brighter. The lantern on the rope moves them all, and you drag the sky to look ahead.

**The colour of the bars** is yellow until you choose another. Slide along the rainbow for any colour in between. This is for the plain style.

**The icon** next to the clock can be Halflight's own, a sun, a moon, a bulb, a half-filled circle or a display.

<br clear="right">

## 9. If a display doesn't respond

<img src="guide/no-control.png" width="300" align="right" alt="A display without a bar, and a note that says what to try">

Halflight never pretends. If it can't reach a display, that display has no bar, and a note says why. Try these in order:

1. Open the monitor's own menu, with its buttons, and look for **DDC/CI**. Turn it on.
2. Turn off **HDR**, eco and dynamic contrast modes. They often lock the brightness.
3. Connect the monitor straight to the computer, without a dock, hub or adapter. Many of those pass the picture but not the commands.
4. Try another cable or port.
5. Click **Look for displays** at the bottom of the panel.

On a Mac, external displays need Apple silicon, and DisplayLink docks can't be controlled.

Still nothing? [Open an issue](https://github.com/divine-benevolence/halflight/issues/new) with the monitor's model, how it's connected, and what the note says.

<br clear="right">

## 10. Update or remove it

| You installed it with | Update | Remove |
| --- | --- | --- |
| The Mac download | Quit Halflight, then replace it with the [newest one](https://github.com/divine-benevolence/halflight/releases/latest) | Turn off **Open at login**, quit it, and move it to the Trash |
| The Windows download | Run the [newest installer](https://github.com/divine-benevolence/halflight/releases/latest) | Settings > Apps > Installed apps > Halflight |
| Homebrew | `brew upgrade --cask halflight` | `brew uninstall --cask halflight` |
| Scoop | `scoop update halflight` | `scoop uninstall halflight` |

[Back to the README](../README.md)
