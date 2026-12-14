# Changelog

## Unreleased

- **Post for you.** `web fill` types into a site's post box the way a person does, so X, Instagram,
  TikTok and Gmail see the text. `web action=upload` puts a file into a page in one call.
- **Asks before posting and uploading.** A press that posts or sends as you, and a file going up to
  a site, take your Yes on a box that shows what is going out. `clippy asks` lists the questions;
  `clippy asks post off` and `clippy asks upload off` are yours alone to run.
- **Your own browser, by your Yes.** `window action=ask_owner` asks you to lend the browser you are
  signed in to for 10 minutes. `web ... window=<handle>` then reads and drives it.
- The question box grows to fit its text, and two questions never stack.
- A browser's file picker takes a file only through `web action=upload`, so a No to an upload can't be walked around.
- More sign-in pages are recognised, and a page that redirects while it is read is read instead of failing.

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
