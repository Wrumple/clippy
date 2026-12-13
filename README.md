<p align="center">
  <img src="assets/banner.svg" width="820" alt="clippy: eyes and hands on the Windows desktop for AI agents">
</p>

<p align="center">
  <a href="https://github.com/tutlouise/clippy/actions/workflows/ci.yml"><img src="https://github.com/tutlouise/clippy/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-5eead4" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%C2%B7%2011-60a5fa" alt="Windows 10 and 11">
  <img src="https://img.shields.io/badge/built%20with-Rust-e6edf7" alt="Built with Rust">
  <img src="https://img.shields.io/badge/protocol-MCP-b6c2d6" alt="Model Context Protocol">
</p>

**clippy lets an AI agent see and use Windows apps without taking over your PC.**
It is one small Rust program: an [MCP](https://modelcontextprotocol.io) server for agents such as
Claude Code, Codex and Cursor, and a command-line tool for you.

The apps the agent starts run on a **hidden desktop**. Your screen, your pointer and your keyboard
stay yours while it works.

```console
> clippy launch command=charmap.exe
started pid 9372 on the ClippyHeadless-16764 desktop (hidden); window 0x5E8090E  charmap.exe  "Character Map"  [22,65 477x430] after 1.0 s

> clippy ui_tree window=0x5E8090E
window 0x5E8090E  charmap.exe  "Character Map"  [22,65 477x430]
e1 Window "Character Map" [15,65 491x437]
  ...
  e4 Edit "Characters to copy :" value="" [158,405 165x26] editable text
  e5 Button "Select" [329,405 75x23] invoke
  e6 Button "Copy" [410,405 75x23] invoke disabled
  e7 CheckBox "Advanced view" [34,449 192x20] invoke toggle:off
  ...
  e11 ComboBox "Font :" value="Arial" [86,106 321x30] collapsed editable
  ...

> clippy act ref=e11 action=select value="Segoe UI"
selected "Segoe UI"
now: ComboBox "Font :" value="Segoe UI" [86,106 321x30] collapsed editable

> clippy act ref=e7 action=toggle
toggled
now: CheckBox "Advanced view" [34,449 192x20] invoke toggle:on

> clippy apps action=stop app=9372
ended pid 9372 (1 process(es))
```

<p align="center">
  <img src="assets/marked-window.png" width="420" alt="Character Map, running on the hidden desktop, as clippy pictures it: every control boxed and numbered"><br>
  <sub>The same window as <code>clippy screenshot marks=true</code> sees it. It was never on the screen.</sub>
</p>

## Why clippy

Most desktop tools for agents take a screenshot, guess a pixel and move your mouse. That is slow,
costs a lot of tokens, breaks when a window is covered, and you cannot use your PC meanwhile.

| What you get | How |
|---|---|
| **Out of your way** | Apps run on a hidden desktop. Your pointer and keyboard are never used, and your screen shows only what needs you: the Yes / No box before a purchase, or clippy's browser when a site wants you to sign in. |
| **Text first** | A window is read as its accessibility tree: names, values and a ref for every control. A whole dialog costs a few hundred tokens. Pictures and OCR are there for when the look matters. |
| **Acts without the pointer** | `act` presses, types, toggles, selects and scrolls through UI Automation. It works on covered and minimized windows and answers in milliseconds. |
| **The web as text** | `web` drives a browser of clippy's own and reads pages as text with refs to click and fill. You sign in to a site yourself; the agent never sees the password. |
| **Private stays private** | Password managers, a browser on your own profile and apps you list as private are never read and are blacked out of every picture and recording. Password fields are never read. |
| **Asks before spending** | A press that looks like a purchase puts a Yes / No box on your screen first. Only your own click answers Yes. |
| **Small** | One 2.8 MB exe and one helper DLL. About 2 MB of memory while idle. No runtime to install, no account, no telemetry. |

## Install

**1. Get it.** Download the zip for your PC from [Releases](https://github.com/tutlouise/clippy/releases)
and unpack it anywhere, or build it:

```console
git clone https://github.com/tutlouise/clippy
cd clippy
cargo build --release
```

**2. Install it.** In the folder with `clippy.exe` (`target\release` after a build):

```console
.\clippy.exe install
```

This copies the program to `%LOCALAPPDATA%\Clippy\bin`, registers the MCP server `clippy` with
Claude Code and Codex where they are installed, adds a short skill file that tells the agent when
to use it, and puts `clippy` on your PATH. It only touches its own entries: a server named
`clippy` that belongs to another program is left alone. `clippy uninstall` takes it all back out.

**3. Check it.** Open a new terminal, then:

```console
clippy doctor
```

**Another MCP client?** `clippy mcp-config` prints the entry to paste into its settings:

```json
{
  "mcpServers": {
    "clippy": {
      "command": "C:\\Users\\you\\AppData\\Local\\Clippy\\bin\\clippy.exe",
      "args": ["serve"]
    }
  }
}
```

Then ask your agent: *"use clippy to open Character Map and tell me what font it shows"*.

## Tools

Every tool is also a command: `clippy <tool> key=value ...`. `clippy help <tool>` explains one.

| Tool | What it does |
|---|---|
| `launch` | Start an app on the hidden desktop |
| `apps` | List, close or stop the apps there |
| `overview` | Monitors, the window in front, every window front to back |
| `ui_tree` | A window's controls as text, each with a ref to act on |
| `find_elements` | Search a window's controls by name, type, id or value |
| `act` | Click, type, toggle, expand, select, scroll or read a control. No pointer |
| `screenshot` | A picture of a window (even a covered one), a region or the screen, with numbered marks if asked |
| `ocr` | Read text from pixels with Windows' own OCR, each line with its box |
| `record` | Record a window or the screen to an MP4, with the app's own sound if asked |
| `wait_for` | Wait for a window, a control or some text to appear or go |
| `web` | clippy's own browser: open a page, read it as text, click, fill |
| `window` | Focus, minimize, maximize, restore, close or move a window |
| `input` | Pointer and key events for the few things `act` can't do. On your own screen it moves your pointer |
| `clipboard` | Read or write the clipboard (your own screen only) |
| `processes` | Running processes with CPU and memory |
| `process` | One process: path, command line, parents, children, windows |
| `system` | CPU, memory, disks, battery, uptime, lock and idle state |

## How it works

<p align="center">
  <img src="assets/how-it-works.svg" width="820" alt="The agent talks to clippy over MCP. clippy runs apps on a hidden desktop and leaves your desktop alone.">
</p>

**The hidden desktop.** Windows can hold several desktops in one sign-in session; you only ever
see one. clippy makes one per agent and starts the agent's apps there. Those apps are real: they
draw, they answer UI Automation, they can be pictured and recorded. They cannot take your focus or
your input, because input goes only to the desktop you are looking at.

**Ghost apps.** An app that draws with the graphics card (a 3D tool, a game, some Electron apps)
has no picture on a hidden desktop. `launch` notices and starts it on your desktop instead,
*cloaked*: it is there for clippy and invisible to you. A small helper DLL, loaded only into that
app, cloaks each of its windows as the window is created.

**Your desktop.** With `desktop=real` a tool works on your own screen. `clippy headless off`
makes that the default, for when you want to watch.

**Reading before looking.** `ui_tree` and `find_elements` ask the app what it shows. That is
cheaper and more exact than a picture, and it gives every control a ref such as `e12` that `act`
takes. `screenshot marks=true` draws the same refs on a picture. `ocr` covers apps that expose no
controls at all.

## Safety: what it does, and where it stops

clippy is built so an agent can work on a PC that is also *your* PC. It keeps your private things
out of what the agent sees and puts you in front of the things that cost money.

- **Private windows.** Known password managers, any browser running on your own profile, and apps
  you add to the private list are shown as `[private]` and nothing more. Their pixels are blacked
  out of screenshots, OCR and recordings. Password fields are never read anywhere.
- **Clipboard.** A copy a password manager marked as private is never read.
- **Purchases.** Before a press on something that reads like buying, paying, bidding or
  subscribing, a Yes / No box appears on your screen naming the button and the site. Only a real
  click from you answers Yes; the agent cannot press it.
- **Launch rules.** The agent cannot start a password manager, or a browser on your own profile,
  through clippy.
- **Secrets on command lines** are masked in process lists.
- **No telemetry.** clippy itself sends nothing anywhere. Its only connection is to the browser
  it started, on this PC. That browser visits the sites the agent opens, as Edge does.
- **Cleans up.** Apps an agent started through the MCP server end when its session ends.

> [!WARNING]
> **clippy is not a sandbox.** The hidden desktop keeps apps out of your way; it does not isolate
> them. They run as you, with your files and your network. An agent that also has a shell (every
> coding agent does) can do whatever your account can do without clippy. The rules above prevent
> accidents and keep private things out of the model's context. They are not a defence against an
> agent that is trying to get around them.

Other things you should know before you run it:

- **The purchase question is a best effort.** It recognises buttons by their words, in several
  languages. A site can word a button in a way it does not know.
- **What the agent reads can steer it.** Text in a window or on a web page goes to the model.
  clippy cannot stop a page from telling your agent what to do.
- **The browser's local port.** While clippy's browser runs, it listens on a local DevTools
  port, which clippy uses to take pictures of pages. Any program on this PC can use that port
  to drive the browser, with the sign-ins you gave it. `clippy devtools off` starts the browser
  without the port; pages are still read and driven, but not pictured on the hidden desktop.
- **You cannot see the hidden desktop.** `clippy apps` lists what runs there, and
  `clippy screenshot` shows it.
- **The helper DLL** (`clippy_ghost.dll`) is loaded into ghost apps through a window-event hook.
  It only acts in a process clippy started, and all it does is cloak that app's windows. Its
  source is [one file](crates/clippy-ghost/src/lib.rs).
- **The binaries are not code-signed.** Windows SmartScreen may warn about a download. Release
  zips carry a [build attestation](https://docs.github.com/actions/security-guides/using-artifact-attestations-to-establish-provenance-for-builds)
  you can check with `gh attestation verify <zip> -R tutlouise/clippy`, or build from source.

Found a way past one of these? See [SECURITY.md](SECURITY.md).

## Numbers

Measured on one desktop PC (Windows 11, release build).

| What | Measured |
|---|---|
| `clippy serve`, idle | about 2 MB of private memory, no CPU |
| `act` on a control | 1 to 10 ms in the server; about 0.3 s as a one-off command |
| `ui_tree` of an app window | about 0.2 s |
| `screenshot` of a window | about 50 ms; a small dialog is about 370 tokens |
| Default picture size | at most 1568 px on the long edge and 1.15 MP, about 1,500 tokens |
| `ocr` of a full window | about 0.15 s |
| `launch` to first window | about 1.2 s |
| Recording a window at 5 fps | about 1% of the PC's CPU |

## Requirements

- Windows 10 version 2004 or later, or Windows 11, on x64.
- `web` uses Microsoft Edge, which comes with Windows 10 and 11.
- `ocr` uses the OCR languages installed in Windows.
- `record` needs Media Foundation (on Windows N editions: the Media Feature Pack). An app's own
  sound needs Windows 11.
- Building from source needs Rust 1.89 or later.

## Build and test

```console
cargo build --release
cargo test
cargo clippy --all-targets -- -D warnings   # the Rust linter, no relation
```

The tests open their windows on private desktops, so running them does not disturb your screen.

## Make your own

`clippy-desktop` is a library as well as a program. A program of your own can give it a different
name, settings folder and extra tools through [`clippy_desktop::ext`](crates/clippy-desktop/src/ext.rs)
and reuse everything else.

## FAQ

**Is this Microsoft's Clippy?** No. This project is not affiliated with or endorsed by Microsoft.
It is named for being a helper on your desktop.

**Is this the Rust linter?** No. That is [rust-clippy](https://github.com/rust-lang/rust-clippy)
(`cargo clippy`).

**Does it work on macOS or Linux?** No. It is built on Windows desktops, UI Automation and
Windows' own OCR and media stack.

**Can I watch the agent work?** Yes. `clippy headless off` makes tools work on your screen, or
ask for pictures with `clippy screenshot`.

**Does the agent see my screen?** Only when it asks for `desktop=real` or you turned headless
off, and never your private windows.

## License

[MIT](LICENSE)
