# Changelog

## 0.5.0

Several agents use clippy's browser at the same time, signed in.

### Added

- Each agent has a window of its own in the one browser. It sees and drives only its own pages, and
  what two agents type at the same moment lands in the right page. Firefox still takes one agent at
  a time.
- A sign-in on your screen stops nobody: a site you sign in to gets a profile of its own, and the
  other agents work on meanwhile. After it, every agent is signed in there.
- `overview` and `apps` list the agent's pages in clippy's browser.

### Changed

- `web action=close` and the end of a session close that agent's pages. The browser ends with the
  last one. A page whose agent was killed is closed within seconds.
- `web action=close everywhere=true` is refused while other agents have pages open.
- A browser started with `launch` has a profile apart from `web`'s, without its sign-ins.
- A cart filled in clippy's browser before you signed in to that site is not carried over.

### Fixed

- `web action=fill` on a box the page had only just made lost letters. The box is read back and
  given the text again when it doesn't match.
- `web action=fill` on a drop-down list said it was set while the list kept its old choice. The
  choice is made now, or the answer says that there is none by that name.
- A page that shows its menus first and its content seconds later is read once the content is there.
- The sign-in window comes back up if it was minimized before you touched it, and a site's own
  sign-in pop-up (Google, Microsoft) is no longer behind it.

## 0.4.1

### Fixed

- When you close the sign-in window yourself, the agent is told at once. On a slow PC the browser's
  process can stay up long after its window: clippy waited for the process, and the next page the
  agent opened could be refused.

## 0.4.0

A site you are asked to sign in to takes one sign-in, in a window you can't mistake for your own.

### Added

- The sign-in window has a teal frame that says "Sign in to linkedin.com for Clippy", no tabs and
  no address bar, and comes up on top of your windows without taking the keyboard.
- clippy sees when you are signed in and closes the window by itself. `web action=signed_in` waits
  for that and tells the agent, also from a shell in the background.
- `window action=restore` shows the minimized window of a browser you lent. Your keyboard stays
  where it is.

### Fixed

- `web window=...` works on a browser you lent. Every such call was sent to the hidden desktop and
  refused, whatever it said.
- An agent told "I'm signed in" no longer takes the window away while it still shows the sign-in
  form: it is told that the sign-in was made in another browser.
- A sign-in made a moment ago is no longer lost: the browser gets 20 s to write it before it is
  ended, up from 4 s.
- LinkedIn's "Join LinkedIn" page, and others like it, are known as a sign-in step.
- Putting the browser on your screen no longer waits 4 s first.

### Changed

- Agents are told to use clippy's own browser for a site that needs your account, and your own
  browser last.

## 0.3.0

Faster answers, and a client can be given only some tools.

### Added

- `CLIPPY_TOOLS` in a client's server entry limits it to the tools it names
  (`"env": {"CLIPPY_TOOLS": "screenshot,ocr"}`). The others are neither listed nor run. See the
  README.

### Faster

- `web close` takes 0.3 s instead of 4.3 s: clippy lets go of the browser's controls first, so
  it exits by itself instead of being ended.
- A `web click` on a button that changes the page in place (a filter, a menu, Add to cart)
  answers in about 1.5 s instead of 3.7 s.
- A page read a second time, with nothing done in between, answers in 0.13 s instead of 1.6 s.
- `web back` on a page in another language takes 2.6 s instead of 6.2 s.
- `act click` answers in about 0.3 s instead of 1.3 s. The first `overview` of a session takes
  55 ms instead of 233 ms.
- `launch` skips its 0.7 s second look when the window has already drawn.

### Changed

- clippy's own Chromium browser no longer offers to translate a page, and no longer shows a
  Restore pages bubble after it was ended. Your own browser is unchanged.
- A window name that matches nothing says the desktop is empty, or lists the windows that are
  there.

## 0.2.2

The Yes / No box looks like a Windows 11 dialog.

### Changed

- The box that asks before a purchase, a post, a send, an upload or a browser loan is drawn in
  your Windows theme, light or dark, with Yes in your accent colour. It was a plain grey box.
- The question is the large line. Where it is asked about sits under it. What is about to go
  out is on a card of its own.
- The box says how long it still waits: `Closes in 90 s`, counting down.
- It has no title bar: drag it by any part that is not a button.
- Unchanged: only a real mouse click on Yes answers Yes, the box never takes the keyboard, and
  No is what it answers when it closes unanswered.

## 0.2.1

More ways round the private-browser wall and the key checks are closed.

### Closed

- A browser's command line is split the way Windows splits it. A quote in the middle of a word,
  a switch inside a quoted address, single quotes, a bare `--` and a shell wrapped round the
  browser (`cmd /c`, `powershell Start-Process`) no longer hide which profile it starts on.
- Edge started with its sign-in turned back on (`--enable-features`, an empty
  `--disable-features` at the end) is refused. An Edge under another file name is known by its
  file details and the DLLs beside it.
- A profile folder whose `Local State` file is over 8 MB counts as yours, and Firefox's own
  files are checked even where a `Local State` file lies beside them.
- A key combo is checked key by key: an extra key on the end (`f12+capslock`,
  `ctrl+w+capslock`) no longer hides developer tools, close, paste, an access key or a key that
  moves the focus.
- `Ctrl+L`, `Alt+D` and `F6` are refused in a browser, the focus is checked again after a key
  that moves it, and the address bar's list of suggestions counts as the address bar.
- A browser you lend is never brought to the front for keys or focus: it takes them only while
  it is already in front.
- A password page is recognised with a user name, a port, a trailing dot or a backslash in its
  address (`https://user@passwords.google.com:443/`).

## 0.2.0

Any browser, posting for you with your Yes, your own browser on loan, and a PC that can be locked.

### New

- **Any browser.** `web` runs Edge, Chrome, Brave, Vivaldi, Opera, Arc and the other Chromium
  browsers, and Firefox, LibreWolf, Waterfox, Zen and Floorp, as clippy's own browser or as yours
  when you lend it. `clippy browser` lists the ones on your PC and picks one; an agent can name one
  for a call (`browser=chrome`). Each has its own sign-ins. Edge, Chrome and Firefox are tested
  live.
- **Post for you.** `web fill` types into a site's post box the way a person does, so X, Instagram,
  TikTok and Gmail see the text. `web action=upload` puts a file into a page in one call.
- **Asks before posting and uploading.** A press that posts or sends as you, and a file going up to
  a site, take your Yes on a box that shows what is going out. `clippy asks` lists the questions;
  `clippy asks post off` and `clippy asks upload off` are yours alone to run.
- **Your own browser, by your Yes.** `window action=ask_owner` asks you to lend the browser you are
  signed in to for 10 minutes. `web ... window=<handle>` then reads and drives it.
- **Works while the PC is locked.** With the PC locked, Remote Desktop closed, a screen saver or a
  permission prompt up, window pictures, OCR of a window, `ui_tree`, `find_elements`, `act` and
  everything on the hidden desktop keep working. A window that draws nothing of itself is pictured
  by Windows' window capture instead of the screen. Only a picture of the whole screen and real
  pointer and keyboard input stop, and they say exactly why and what still works.

### Better

- A page is read once it has stood still, instead of after a fixed wait: faster on most pages, and
  a page that fills in late is no longer read empty.
- More sign-in pages are recognised, and a page that redirects while it is read is read instead of
  failing.
- The question box grows to fit its text, and two questions never stack. It shows the start and
  end of a long text with its length, and a mail's To and Subject. A No to a post, a send or an
  upload holds for 5 minutes.
- A window that runs as administrator is named as the reason clippy can't picture or drive it
  (Windows' UIPI), and a screen copy refused in a Remote Desktop session says the client's window
  is minimized and which setting keeps it drawing.

### Closed

- A browser you lend that shows one of its own pages (settings, passwords, history, extensions) is
  private again until it goes back to a site.
- A browser you lend is never closed, ended, moved or brought forward, and a browser's developer
  tools are off limits everywhere.
- A browser's file picker takes a file only through `web action=upload`, so a No to an upload
  can't be walked around. A drag from another window and a paste of a copied file or picture into
  a page are refused; upload paths must be on this PC's own drives.
- Enter on a chat site asks "Send this as you on <site>?"; replies and comments on Reddit,
  YouTube, LinkedIn and GitHub ask.
- Keys, typing and clicks on your own screen are checked again at the press: they stop when the
  window in front (or under the click) is no longer the one checked, a key that brings another
  window forward (Alt+Tab, a Windows-key combo, Alt+F4) may only end a list, and a file picker an
  earlier key opened takes only the keys that leave it.
- `clippy asks ... off` typed into a shell that clippy itself started (under any name), or on a
  hidden desktop, is refused like an agent's own command.
- An app that draws black on the hidden desktop is pointed to `desktop=ghost`, not to a tool plain
  clippy doesn't have.

## 0.1.0

First public release.

- MCP server (`clippy serve`) and command-line tool with 17 tools: `launch`, `apps`, `overview`,
  `ui_tree`, `find_elements`, `act`, `screenshot`, `ocr`, `record`, `wait_for`, `web`, `window`,
  `input`, `clipboard`, `processes`, `process`, `system`.
- Apps run on a hidden desktop by default; apps that draw with the graphics card run as cloaked
  ghost apps.
- Private windows are never read and are blacked out of pictures and recordings.
- A press that spends money asks the owner first.
- `clippy install`, `uninstall`, `doctor`, `mcp-config`, `help`. `install --help` prints the help,
  and an argument `install` or `uninstall` does not know is refused before anything is changed.
- `install.ps1`: a one-line install from the latest release, with a checksum check.
