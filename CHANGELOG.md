# Changelog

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
