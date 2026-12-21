<p align="center">
  <img src="assets/hero.webp" alt="clippy. Your AI agent gets its own Windows desktop. You keep yours.">
</p>

<p align="center">
  <a href="https://github.com/tutlouise/clippy/releases/latest"><img src="https://img.shields.io/github/v/release/tutlouise/clippy?style=flat-square&label=release&labelColor=0d1420&color=5eead4" alt="Latest release"></a>
  <a href="https://github.com/tutlouise/clippy/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/tutlouise/clippy/ci.yml?branch=main&style=flat-square&label=CI&labelColor=0d1420" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-5eead4?style=flat-square&labelColor=0d1420" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%C2%B7%2011-60a5fa?style=flat-square&labelColor=0d1420" alt="Windows 10 and 11">
  <a href="https://modelcontextprotocol.io"><img src="https://img.shields.io/badge/MCP-server%20%2B%20CLI-b6c2d6?style=flat-square&labelColor=0d1420" alt="Model Context Protocol server and command line"></a>
</p>

<p align="center">
  An <a href="https://modelcontextprotocol.io">MCP</a> server that lets <b>Claude Code, Codex, Cursor</b> and other agents<br>
  open, read and drive real Windows apps and browsers on a <b>hidden desktop</b>.<br>
  Your screen, pointer and keyboard stay yours. One 3.1 MB Rust program. No account, no cloud, no telemetry.
</p>

<p align="center">
  <a href="#quick-start"><b>Quick start</b></a> ·
  <a href="#what-you-can-ask-for"><b>Examples</b></a> ·
  <a href="#tools"><b>Tools</b></a> ·
  <a href="#posting-mail-and-your-own-browser"><b>Posting and mail</b></a> ·
  <a href="#safety-what-it-does-and-where-it-stops"><b>Safety</b></a> ·
  <a href="#faq"><b>FAQ</b></a>
</p>

<p align="center">
  <img src="assets/demo.gif" width="860" alt="A terminal runs clippy commands: launch Character Map on a hidden desktop, read its controls as text, select a font and toggle a checkbox by ref, take a marked picture, stop the app. The app never appears on the user's screen.">
</p>

## Quick start

In PowerShell:

```powershell
irm https://raw.githubusercontent.com/tutlouise/clippy/main/install.ps1 | iex
```

This downloads the latest release, checks its checksum and registers clippy with Claude Code and
Codex ([what the script does](install.ps1), [other ways to install](#install)). Then open a new
terminal, start your agent and ask:

> Use clippy to open Character Map, switch the font to Wingdings and tell me what the first
> character looks like.

Nothing appears on your screen. The agent answers anyway.

## Why clippy

Most desktop tools for agents take a screenshot, guess a pixel and move your mouse. That is slow,
costs a lot of tokens, breaks when a window is covered, and you cannot use your PC meanwhile.

<table>
<tr>
<td width="50%" valign="top">
<img src="assets/icons/hidden.svg" width="44" alt=""><br>
<b>Out of your way</b><br>
Apps run on a hidden desktop. Your pointer and keyboard are never used. Your screen shows only
what needs you: a Yes / No box, or a site that wants you to sign in.
</td>
<td width="50%" valign="top">
<img src="assets/icons/text.svg" width="44" alt=""><br>
<b>Text first</b><br>
A window is read as its accessibility tree: names, values and a ref for every control. A whole
dialog costs a few hundred tokens. Pictures and OCR are there when the look matters.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<img src="assets/icons/act.svg" width="44" alt=""><br>
<b>Acts without the pointer</b><br>
<code>act</code> presses, types, toggles, selects and scrolls through UI Automation. It works on
covered and minimized windows and answers in milliseconds.
</td>
<td width="50%" valign="top">
<img src="assets/icons/apps.svg" width="44" alt=""><br>
<b>Any app</b><br>
Win32, WinForms, WPF, WinUI, Electron and browsers are read as controls. Apps that draw
everything themselves, such as games and canvases, are read with OCR and pictures.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<img src="assets/icons/web.svg" width="44" alt=""><br>
<b>Any browser, read as text</b><br>
<code>web</code> drives a real browser of clippy's own: Edge, Chrome, Brave, Firefox or whichever
you have. Pages come back as text with refs to click and fill. You sign in yourself, once.
</td>
<td width="50%" valign="top">
<img src="assets/icons/asks.svg" width="44" alt=""><br>
<b>Asks before spending or posting</b><br>
A press that buys, posts, sends or uploads puts a Yes / No box on your screen first, with what
is about to go out. Only your own click answers Yes.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<img src="assets/icons/private.svg" width="44" alt=""><br>
<b>Private stays private</b><br>
Password managers, a browser on your own profile and apps you list as private are never read,
and are blacked out of every picture and recording. Password fields are never read.
</td>
<td width="50%" valign="top">
<img src="assets/icons/small.svg" width="44" alt=""><br>
<b>Small</b><br>
One 3.1 MB exe and one helper DLL. About 2 MB of memory while idle. No runtime to install, no
account, nothing sent anywhere.
</td>
</tr>
</table>

## What you can ask for

<table>
<tr>
<td width="50%" valign="top">
<b>Test the app it just built</b><br>
<i>"Run the build, open Settings and check that Save stays disabled until a name is typed. Show me a screenshot."</i>
</td>
<td width="50%" valign="top">
<b>Drive apps that have no API</b><br>
<i>"Click through the installer with the defaults and tell me where it stops."</i>
</td>
</tr>
<tr>
<td width="50%" valign="top">
<b>Shop the web like a person</b><br>
<i>"Find three 1 TB NVMe drives under $80 and put the best one in the cart."</i> It stops for your Yes before anything is bought.
</td>
<td width="50%" valign="top">
<b>Post and read mail</b><br>
<i>"Post this clip to TikTok and YouTube Shorts with the caption 'First flight'."</i> You see the post and say Yes first.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<b>Show you what it did</b><br>
<i>"Record ten seconds of the new loading animation so I can look at it."</i>
</td>
<td width="50%" valign="top">
<b>Look at the machine</b><br>
<i>"What is using all my memory? Is anything stuck?"</i>
</td>
</tr>
</table>

## How it compares

| | **clippy** | Screenshot-and-click tools | Browser-only tools |
|---|---|---|---|
| Works with desktop apps | **Yes** | Yes | No |
| Your mouse and keyboard stay free | **Yes** | No | Yes |
| How a window is read | **Text with refs; pictures when asked** | A picture at every step | Page text |
| Covered or minimized windows | **Work** | Do not | Not applicable |
| Private windows kept from the model | **Yes** | Whatever is on screen is sent | Not applicable |
| Asks you before a purchase or a post | **Yes** | Varies | Varies |
| Browsers | **Any on the PC: Edge, Chrome, Brave, Firefox and others** | Whatever is on screen | Usually one |
| Runs on | **Windows** | Varies | Anywhere |

## Install

**The one-liner** (above) is the short way. By hand:

1. Download the zip from [Releases](https://github.com/tutlouise/clippy/releases/latest) and unpack
   it anywhere. Or build it: `git clone https://github.com/tutlouise/clippy`, then
   `cargo build --release` (the program lands in `target\release`).
2. In that folder run `.\clippy.exe install`.
3. Open a new terminal and run `clippy doctor`. It checks what the tools need on this PC, one line
   each.

`install` copies the program to `%LOCALAPPDATA%\Clippy\bin`, registers the MCP server `clippy`
with Claude Code and Codex where they are installed, adds a short skill file that tells the agent
when to use it, and puts `clippy` on your PATH. It only touches its own entries: a server named
`clippy` that belongs to another program is left alone. `clippy uninstall` takes it all back out.

### Other MCP clients

`clippy mcp-config` prints the entry with the right path for your PC:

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

<details>
<summary><b>Cursor</b></summary>

Paste it into `%USERPROFILE%\.cursor\mcp.json` (or `.cursor\mcp.json` in a project).
</details>

<details>
<summary><b>Claude Desktop</b></summary>

Settings, Developer, Edit Config opens `claude_desktop_config.json`. Paste it there and restart
the app.
</details>

<details>
<summary><b>VS Code (GitHub Copilot agent mode)</b></summary>

VS Code names the list `servers`. In `.vscode\mcp.json`:

```json
{
  "servers": {
    "clippy": {
      "type": "stdio",
      "command": "C:\\Users\\you\\AppData\\Local\\Clippy\\bin\\clippy.exe",
      "args": ["serve"]
    }
  }
}
```
</details>

<details>
<summary><b>Gemini CLI</b></summary>

Paste it into `%USERPROFILE%\.gemini\settings.json`.
</details>

<details>
<summary><b>Claude Code or Codex, by hand</b></summary>

`clippy install` does this for you. The commands it stands for:

```powershell
claude mcp add -s user clippy -- "$env:LOCALAPPDATA\Clippy\bin\clippy.exe" serve
codex mcp add clippy -- "$env:LOCALAPPDATA\Clippy\bin\clippy.exe" serve
```
</details>

Any other client that speaks MCP over stdio works the same way: the command is `clippy.exe`, the
one argument is `serve`.

To hand a client only some tools, give its server entry the environment variable `CLIPPY_TOOLS`
with their names, separated by commas (`"env": {"CLIPPY_TOOLS": "screenshot,ocr"}`). The other
tools are neither listed nor run, and the client reads only those descriptions.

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
| `web` | A browser of clippy's own (any you have): open a page, read it as text, click, fill, upload a file |
| `window` | Focus, minimize, maximize, restore, close or move a window; ask you to lend your own browser |
| `input` | Pointer and key events for the few things `act` can't do. On your own screen it moves your pointer |
| `clipboard` | Read or write the clipboard (your own screen only) |
| `processes` | Running processes with CPU and memory |
| `process` | One process: path, command line, parents, children, windows |
| `system` | CPU, memory, disks, battery, uptime, lock and idle state |

## Posting, mail and your own browser

You sign in to each site once, yourself. Your own browser is lent only by your Yes, for 10
minutes. Before anything is bought, posted, sent or uploaded, a box on your screen shows what is
going out, and only your click answers it.

<details>
<summary><b>How signing in, lending and the questions work</b></summary>

**Signing in.** clippy's browser starts with no sign-ins. `web action=owner url=...` puts it on
your screen so you sign in to a site yourself; after that the agent uses the site hidden. The
agent never types or sees your password.

**Your own browser, by your Yes.** The browser you already use is private to clippy: never read,
never driven. When a task needs a page you are signed in to there, the agent can ask
(`window action=ask_owner`). A box on your screen names the browser and the window. Your Yes lends
that one browser for 10 minutes; after a No it cannot ask again for 5. Password managers and other
private apps can never be lent.

- While it is lent, the agent can read and click every window and tab of that browser, signed in
  as you. That includes whatever a password manager extension shows inside it. Lend it for a
  task, not by habit.
- Typing there needs that window in front. clippy never takes your keyboard, pointer or
  foreground for it.
- Your tabs and windows are yours: a page the agent opens goes in a new tab, and no clippy tool
  closes, ends, moves or brings forward that browser.

**The questions.** Each is a box on your screen that only your own click answers.

| Before | The box shows |
|---|---|
| A press that spends | The button and the site |
| A press that posts or sends as you | The button, the site and the text about to go out (a mail's To and Subject too) |
| Enter on a chat site (Discord, Slack, WhatsApp and others) | The site and the message |
| A file going up to a site | The file's name, size and folder, and the site |

A long text shows its start, its end and its length. A No to a post, a send or an upload holds
for 5 minutes for that same question. A file or a picture reaches a page only through `web action=upload`: a drag from
another window and a paste of a copied file are refused. A browser's developer tools are off
limits, because script typed there would press anything unasked.

`clippy asks` lists them. `clippy asks post off` and `clippy asks upload off` turn those two off.
Only you can do that, from your own terminal (Windows Terminal or PowerShell): an agent's shell,
a terminal clippy started, a script and an editor's terminal are refused. That guards against an
agent's own command, not against a program that edits clippy's settings file. The spend question
has no off switch.

**Know the limits.** The questions guard against a mistaken or misled agent using clippy's own
tools. They are not a wall against a program that sets out to get round them: an agent that also
has a shell can do more than clippy lets it. Sites have rules about automation, and a site can limit an account that
posts through a driven browser. clippy goes at a person's pace and never solves a human check,
but that risk is yours. The questions know a button by its words, on the sites and in the
languages they carry; a site can word one differently.

</details>

## On the command line

The same tools work from a terminal, which is the quickest way to see what an agent sees. This is
a real session.

<details>
<summary><b>The session as text</b></summary>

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

</details>

<p align="center">
  <img src="assets/marked-window.png" width="300" alt="Character Map, running on the hidden desktop, as clippy pictures it: every control boxed and numbered"><br>
  <sub>The same window as <code>clippy screenshot marks=true</code> sees it. It was never on the screen.</sub>
</p>

A web page comes back as text, with a ref for everything that can be pressed or filled. Here
it is in Chrome, on the hidden desktop:

<p align="center">
  <img src="assets/web.gif" width="860" alt="A terminal runs clippy web commands: list the browsers on the PC, open a book shop in Chrome, read it as text, click a category and a book by ref, close the browser. Chrome runs on the hidden desktop and never appears on the user's screen.">
</p>

## How it works

<p align="center">
  <img src="assets/how-it-works.svg" width="820" alt="The agent talks to clippy over MCP. clippy runs apps on a hidden desktop and leaves your desktop alone.">
</p>

<details>
<summary><b>The hidden desktop, ghost apps and reading before looking</b></summary>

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

</details>

## Safety: what it does, and where it stops

clippy is built so an agent can work on a PC that is also *your* PC. It keeps your private things
out of what the agent sees and puts you in front of the things that cost money.

- **Private windows.** Known password managers, any browser running on your own profile, and apps
  you add to the private list are shown as `[private]` and nothing more. The list is the
  `CLIPPY_PRIVATE` environment variable, program names separated by `;`
  (`setx CLIPPY_PRIVATE "Signal.exe;Telegram.exe"`, then restart your agent). Their pixels are blacked
  out of screenshots, OCR and recordings. Password fields are never read anywhere. Your own
  browser is the one thing here you can lend, by your Yes on a box, for 10 minutes.
- **Clipboard.** A copy a password manager marked as private is never read.
- **Purchases.** Before a press on something that reads like buying, paying, bidding or
  subscribing, a Yes / No box appears on your screen naming the button and the site. Only a real
  click from you answers Yes; the agent cannot press it.
- **Posts and uploads.** Before a press that posts or sends as you, and before a file of yours
  goes up to a site, the same box asks, with what is about to go out.
- **Launch rules.** The agent cannot start a password manager, or a browser on your own profile,
  through clippy.
- **Secrets on command lines** are masked in process lists.
- **No telemetry.** clippy itself sends nothing anywhere. Its only connection is to the browser
  it started, on this PC. That browser visits the sites the agent opens, as any browser does.
- **Cleans up.** Apps an agent started through the MCP server end when its session ends.

> [!WARNING]
> **clippy is not a sandbox.** The hidden desktop keeps apps out of your way; it does not isolate
> them. They run as you, with your files and your network. An agent that also has a shell (every
> coding agent does) can do whatever your account can do without clippy. The rules above prevent
> accidents and keep private things out of the model's context. They are not a defence against an
> agent that is trying to get around them.

<details>
<summary><b>Other things to know before you run it</b></summary>

- **The questions are a best effort.** They recognise buttons by their words, in several
  languages. A site can word a button in a way they do not know.
- **What the agent reads can steer it.** Text in a window or on a web page goes to the model.
  clippy cannot stop a page from telling your agent what to do.
- **The browser's local port.** While clippy's browser runs, it listens on a local DevTools
  port, which clippy uses to take pictures of pages. Any program on this PC can use that port
  to drive the browser, with the sign-ins you gave it. `clippy devtools off` starts the browser
  without the port; pages are still read and driven, but not pictured on the hidden desktop.
- **You cannot see the hidden desktop.** `clippy apps` lists what runs there, and
  `clippy screenshot` shows it.
- **The helper DLL** (`clippy_ghost.dll`) is loaded into ghost apps through a window-event hook.
  It only acts in a process clippy started, and all it does is keep that app's windows cloaked
  and off your monitors. Its
  source is [one file](crates/clippy-ghost/src/lib.rs).
- **Do not start online games through clippy.** A game with anti-cheat can treat any helper DLL
  in its process as tampering. clippy does not know which games those are.
- **The binaries are not code-signed.** Windows SmartScreen may warn about a download. Release
  zips carry a [build attestation](https://docs.github.com/actions/security-guides/using-artifact-attestations-to-establish-provenance-for-builds)
  you can check with `gh attestation verify <zip> -R tutlouise/clippy`, or build from source.

</details>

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
| `web` open, browser not yet running | about 2.7 s to the page as text |
| `web` open, browser running | about 0.8 s for a full page, 2.2 s for a small one |
| `web` read | 0.1 to 1.6 s: a page is read once it has stood still; read again, at once |
| `web` click that changes the page in place | about 1.5 s |
| `web` close | about 0.3 s |
| Recording a window at 5 fps | about 1% of the PC's CPU |

## Requirements

- Windows 10 version 2004 or later, or Windows 11, on x64.
- `web` uses a browser you have: your default one when clippy supports it, else Edge, which
  comes with Windows. `clippy browser` lists the ones found; `clippy browser chrome` picks one,
  and an agent can name one for a call (`browser=chrome`). Supported: Edge, Chrome, Brave,
  Vivaldi, Opera, Opera GX, Chromium, Arc, Yandex, Thorium, Whale, Firefox, LibreWolf, Waterfox,
  Zen and Floorp. Edge, Chrome and Firefox are tested live; the others are driven the way
  their family (Chromium or Firefox) is.
- `ocr` uses the OCR languages installed in Windows.
- `record` needs Media Foundation (on Windows N editions: the Media Feature Pack). An app's own
  sound needs Windows 11.
- Building from source needs Rust; `rustup` installs the version `rust-toolchain.toml` names.

## Roadmap

Planned, in rough order. Say what you need in [Discussions](https://github.com/tutlouise/clippy/discussions).

- `winget` and Scoop packages
- Code-signed releases
- ARM64 builds
- A live view of the hidden desktop, to watch an agent work in a window of your own

## Build and test

```console
cargo build --release
cargo test
cargo clippy --all-targets -- -D warnings   # the Rust linter, no relation
```

The tests open their windows on private desktops, so running them does not disturb your screen.
[CONTRIBUTING.md](CONTRIBUTING.md) has the layout and the rules for a change.

## Make your own

`clippy-desktop` is a library as well as a program. A program of your own can give it a different
name, settings folder and extra tools through [`clippy_desktop::ext`](crates/clippy-desktop/src/ext.rs)
and reuse everything else.

## FAQ

<details>
<summary><b>Is this Microsoft's Clippy?</b></summary>

No. This project is not affiliated with or endorsed by Microsoft.
It is named for being a helper on your desktop.

</details>
<details>
<summary><b>Is this the Rust linter?</b></summary>

No. That is [rust-clippy](https://github.com/rust-lang/rust-clippy)
(`cargo clippy`).

</details>
<details>
<summary><b>Which agents does it work with?</b></summary>

Any MCP client that can start a local program: Claude Code,
Codex, Cursor, Claude Desktop, VS Code, Gemini CLI and others. It also works with no agent at all,
from a terminal.

</details>
<details>
<summary><b>Can it use the browser I'm already signed in to?</b></summary>

Only when you say Yes to a box on your
screen, and then for 10 minutes. Otherwise it uses its own.

</details>
<details>
<summary><b>Will it post or send without asking me?</b></summary>

No, unless you turn that question off yourself with
`clippy asks post off`.

</details>
<details>
<summary><b>Does it need administrator rights?</b></summary>

No. It installs and runs as you.

</details>
<details>
<summary><b>Does it work on macOS or Linux?</b></summary>

No. It is built on Windows desktops, UI Automation and
Windows' own OCR and media stack.

</details>
<details>
<summary><b>Can I watch the agent work?</b></summary>

Yes. `clippy headless off` makes tools work on your screen, or
ask for pictures with `clippy screenshot` and videos with `clippy record`.

</details>
<details>
<summary><b>Does the agent see my screen?</b></summary>

Only when it asks for `desktop=real` or you turned headless
off, and never your private windows.

</details>
<details>
<summary><b>Which browsers work?</b></summary>

Any browser of the Chromium or Firefox family: Edge, Chrome, Brave,
Vivaldi, Opera, Arc, Firefox, LibreWolf, Zen and others. clippy's browser gets a profile of its
own for each, so your own browser's sign-ins and history stay out of it.

</details>
<details>
<summary><b>Which apps work?</b></summary>

Anything that exposes its controls to Windows works best: Win32, WinForms,
WPF, WinUI, Electron and browsers. Apps that draw everything themselves (games, canvases, some Qt
apps) are read with `ocr` and pictures.

</details>
<details>
<summary><b>Windows warned me about the download. Is it safe?</b></summary>

The release is not code-signed yet, so SmartScreen does not know it. Check the zip with
`gh attestation verify <zip> -R tutlouise/clippy`, or build from source.

</details>

## License

[MIT](LICENSE). If clippy saved you from a fight over your own mouse, a star helps other people
find it.
