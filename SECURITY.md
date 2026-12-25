# Security

## Report a problem

Please report it privately: open the repository's **Security** tab and choose
**Report a vulnerability**. You will get an answer there. Please do not open a public issue for
something that exposes people's private data.

## What counts

clippy makes these promises. A way to break one is a security bug:

- A private window (a password manager, a browser on the owner's own profile, an app on the
  private list) has its content shown: in `ui_tree`, `find_elements`, `ocr`, a screenshot, a
  recording, a window title or the clipboard.
- A password field's value is read.
- A press that spends money, posts or sends as the owner, or a file going up to a site, goes
  through with no question to the owner, or the question can be answered by the agent.
- The question names a different site, button or text than the one going out.
- A private window is typed into, clicked or driven by a clippy tool.
- The owner's own browser is read or driven without their Yes to lend it, after the 10 minutes,
  or while it shows one of its own pages (settings, passwords, history, extensions).
- `clippy asks post off` or `upload off` is taken from an agent's own command or from a shell
  that clippy started.
- A tool reaches the owner's own desktop (their screen, pointer or keyboard) without
  `desktop=real` and with headless on. By design these do appear there: the questions,
  the browser when the owner is asked to sign in (`web action=owner`) with its frame, and ghost apps, which
  run on the owner's desktop cloaked.
- The helper DLL acts in a process clippy did not start.
- `clippy install` or `uninstall` damages another program's settings.
- A secret on a command line is printed unmasked.

## What does not

clippy is not a sandbox, and says so. These are known limits, not bugs:

- An agent with its own shell doing something directly, without clippy.
- The agent being steered by text it read in a window or on a web page.
- An app on the hidden desktop reading the owner's files or using their network. It runs as the
  owner.
- Another program on the PC driving clippy's browser through its local DevTools port.
  `clippy devtools off` runs the browser without the port.
- A purchase button worded in a way the question does not recognise. Please do open a normal
  issue with the wording, so it can be added.

## Checking a download

Release zips are built by GitHub Actions from the tagged source and carry a build attestation:

```console
gh attestation verify clippy-<version>-x86_64-pc-windows-msvc.zip -R Wrumple/clippy
```
