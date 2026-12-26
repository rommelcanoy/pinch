<div align="center">

<img src="docs/hero.png" alt="Pinch: hold Command and scroll to pinch-zoom" width="100%">

# Pinch

**Hold ⌘ and scroll to pinch-zoom. Trackpad zoom for any mouse.**

![macOS 13+](https://img.shields.io/badge/macOS-13%2B-111?logo=apple&logoColor=white)
![Rust](https://img.shields.io/badge/Rust-no%20crates-111?logo=rust&logoColor=white)
![Size](https://img.shields.io/badge/app-under%201%20MB-111)

</div>

## What it does

Many Mac apps, CapCut's timeline for one, zoom when you pinch on a trackpad. A mouse can't pinch, so its wheel only scrolls.

Pinch fixes that. While you hold **⌘**, it turns each wheel click into a real trackpad pinch gesture, so the app under your cursor zooms exactly as it would on a trackpad. Without ⌘ held, your wheel scrolls as usual.

## Features

- **Real pinch gestures**, not a keyboard-shortcut workaround, so apps zoom the way they do for a trackpad.
- **Smoothness slider**, from an instant step per click to a long trackpad-like glide.
- **Speed slider** and **reverse direction**.
- **Menu bar only**: no Dock icon, one click to switch it on or off.
- **Open at login**.
- **Tiny**: one Rust file, no dependencies, under 1 MB installed.

<div align="center">
<img src="docs/settings.png" alt="Pinch settings window" width="347">
</div>

## Install

Download **Pinch.dmg** from the [latest release](https://github.com/rommelcanoy/pinch/releases/latest), open it and drag Pinch to Applications. It needs macOS 13 or later on an Apple Silicon Mac.

Pinch is not signed with an Apple Developer ID, so the first launch is blocked: open **System Settings → Privacy & Security** and click **Open Anyway**.

### Build from source

You need Rust (`brew install rust`).

```bash
git clone https://github.com/rommelcanoy/pinch.git
cd pinch
./build.sh
open /Applications/Pinch.app
```

## Permission

Pinch needs **Accessibility** access to read scroll events and post the zoom gesture. On first launch it shows a warning with a button that opens the right page in System Settings; switch **Pinch** on there and the warning disappears.

Each rebuild changes the app's signature, so macOS asks for this permission again after you run `build.sh`.

## Works alongside

- **Mos, LinearMouse** and other smooth-scrolling tools: start Pinch after them so it sees the wheel first.
- **Trackpads** are left alone; they already pinch.

## How it works

Pinch installs an event tap for scroll-wheel events. When ⌘ is held and the event comes from a wheel, it swallows the scroll and posts magnify gesture events instead, eased over a few frames by a small animator thread. The interface is plain AppKit, driven from Rust through the Objective-C runtime.

```
main.rs      the whole app
build.sh     compiles, bundles, signs and installs Pinch.app
logo/        logo sources (SVG)
```

Run the unit test with `rustc --edition 2021 --test main.rs -o /tmp/pinch-test && /tmp/pinch-test`.

## Credits

The gesture event format is derived from [Mac Mouse Fix](https://github.com/noah-nuebling/mac-mouse-fix) by Noah Nübling, which documents the otherwise undocumented fields macOS uses for pinch events. If you want much more than Cmd + scroll zoom, use Mac Mouse Fix.

README layout inspired by [Best-README-Template](https://github.com/othneildrew/Best-README-Template) and [awesome-readme](https://github.com/matiassingers/awesome-readme); badges by [Shields.io](https://github.com/badges/shields).
