//! The seam a program built on this crate uses: its names ([`Brand`]) and what it adds
//! ([`Ext`]: tools, subcommands, privacy rules, hooks). Set once at start ([`set`], which
//! [`crate::cli::main`] does); until then, and in a program that sets none, [`Ext::DEFAULT`].

use crate::install::{Places, Report};
use crate::tools::{Ctx, Res, Tool};
use serde_json::Value;
use std::sync::OnceLock;

/// Every name the program shows or leaves on the PC.
#[derive(Clone, Copy, Debug)]
pub struct Brand {
    /// The product's name (MCP `serverInfo.title`).
    pub product: &'static str,
    /// The program's name: its file is `<program>.exe`; the CLI's usage and messages name it.
    pub program: &'static str,
    /// The version `--version` and MCP `serverInfo.version` give.
    pub version: &'static str,
    /// The prefix of its environment variables: `<PREFIX>_HEADLESS`, `<PREFIX>_PRIVATE`,
    /// `<PREFIX>_AGENT`, `<PREFIX>_GHOST_LOG`.
    pub env_prefix: &'static str,
    /// Its settings folder under `%LOCALAPPDATA%` (`settings.json`, the browser profile).
    pub settings_dir: &'static str,
    /// Where `install` puts the program, under `%LOCALAPPDATA%`.
    pub bin_dir: &'static str,
    /// The base of the hidden desktop's name (`<desktop>-<agent id>`).
    pub desktop: &'static str,
    /// The start of every temp file's name (`<prefix>-refs.json`, `<prefix>-rec-*.mp4`).
    pub temp_prefix: &'static str,
    /// MCP `serverInfo.name`.
    pub server_name: &'static str,
    /// The key that marks a private process in `processes` / `process` answers.
    pub private_field: &'static str,
    /// The app the extension's own privacy rules protect, named in refusals ("<app> or a
    /// password manager"). None: "a private app".
    pub private_app: Option<&'static str>,
}

impl Brand {
    /// clippy's own names: `clippy.exe`, `CLIPPY_*`, `%LOCALAPPDATA%\Clippy`.
    pub const DEFAULT: Brand = Brand {
        product: "Clippy",
        program: "clippy",
        version: crate::VERSION,
        env_prefix: "CLIPPY",
        settings_dir: "Clippy",
        bin_dir: r"Clippy\bin",
        desktop: "ClippyHeadless",
        temp_prefix: "clippy",
        server_name: "clippy",
        private_field: "private",
        private_app: None,
    };

    /// The program's file name.
    pub fn exe(&self) -> String {
        format!("{}.exe", self.program)
    }

    /// The environment variable `<PREFIX>_<name>`.
    pub fn env(&self, name: &str) -> String {
        format!("{}_{name}", self.env_prefix)
    }

    /// A temp file's name: `<prefix>-<rest>`.
    pub fn temp(&self, rest: &str) -> String {
        format!("{}-{rest}", self.temp_prefix)
    }

    /// What a private window is, in a refusal: "<app> or a password manager".
    pub fn private_kind(&self) -> String {
        format!(
            "{} or a password manager",
            self.private_app.unwrap_or("a private app")
        )
    }
}

/// A subcommand of the extension's own (`<program> <name> ...`).
pub struct Command {
    /// The first word of the command line.
    pub name: &'static str,
    /// Its line in the usage text, whole (with its newline); None: not listed.
    pub usage: Option<&'static str>,
    /// Run it with the words after the name: the process's exit code.
    pub run: fn(&[String]) -> i32,
}

/// What a privacy rule may ask about a process (the scan's own lookups: a test passes tables).
pub struct Lookups<'a> {
    /// A process's command line by pid, None when it can't be read.
    pub command_line: &'a dyn Fn(u32) -> Option<String>,
    /// A process's program file by pid, None when it can't be read.
    pub image_path: &'a dyn Fn(u32) -> Option<String>,
}

/// `desktop=session`: a second Windows session the extension provides.
pub struct Session {
    /// Run a tool there.
    pub forward: fn(&str, Value) -> Res,
    /// Whether it is up now.
    pub ready: fn() -> bool,
}

/// A second "Headless apps" switch kept by the program that runs clippy (its own settings).
pub struct AppSwitch {
    /// The text of the JSON file holding `headless_apps`.
    pub read: fn() -> Option<String>,
    /// What `headless` names when this switch holds it off.
    pub label: &'static str,
}

/// A name the program was installed under before: `install` takes it away.
pub struct Former {
    /// The former MCP server's name: its entry goes when its command is [`Former::program`].
    pub server: &'static str,
    /// The former program's file name.
    pub program: &'static str,
    /// Run after the program is copied, before the skill and the servers are written.
    pub before_register: fn(&Places, &mut Report),
}

/// A privacy rule: a process's image name, pid and lookups in, its label out when it is private.
pub type PrivateRule = fn(&str, u32, &Lookups) -> Option<String>;

/// A launch rule: a command line and the folder it starts in (when given) in, why it must not
/// be started out.
pub type LaunchRefusal = fn(&str, Option<&str>) -> Option<String>;
/// `install`'s arguments in, the MCP server entry's environment variables out.
pub type InstallEnv = fn(&[String]) -> Vec<(String, String)>;

/// What a program built on this crate adds to clippy: given once to [`crate::cli::main`].
/// Start from [`Ext::DEFAULT`] and set what differs.
pub struct Ext {
    /// The program's names.
    pub brand: Brand,
    /// Tools after the core ones.
    pub tools: &'static [Tool],
    /// Which of [`Ext::tools`] look at no desktop (they run where they are called).
    pub desktop_free: &'static [&'static str],
    /// Subcommands of the program's own, beside the tools.
    pub commands: &'static [Command],
    /// Why a process is private by the extension's rules (its label), None when not. Asked of
    /// every process the scan does not already take for private.
    pub private_rule: Option<PrivateRule>,
    /// Why a command line must not be started, by the extension's rules: the line, and the
    /// folder it starts in when the caller gave one (where its relative names are).
    pub launch_refusal: Option<LaunchRefusal>,
    /// Appended to the MCP `instructions`.
    pub instructions: &'static str,
    /// The skill `install` writes (`skills/clippy/SKILL.md`).
    pub skill: &'static str,
    /// Run as an MCP server's input ends.
    pub session_end: Option<fn(&mut Ctx)>,
    /// `desktop=session`, when the program provides a second Windows session.
    pub session: Option<Session>,
    /// A second "Headless apps" switch in the program's own settings.
    pub headless_switch: Option<AppSwitch>,
    /// A name the program was installed under before.
    pub former: Option<Former>,
    /// Environment variables the MCP server entry carries, from `install`'s arguments.
    pub install_env: Option<InstallEnv>,
    /// `install`'s flags of the program's own, each followed by a value (`--data <folder>`):
    /// any other argument `install` does not know is refused before anything is changed.
    pub install_flags: &'static [&'static str],
    /// `install` adds the program's folder to the user's `Path` (and `uninstall` takes it out),
    /// so a new terminal runs it by name; `install --no-path` skips it.
    pub add_to_path: bool,
}

impl Ext {
    /// Plain clippy: [`Brand::DEFAULT`], no tools, commands or rules of its own.
    pub const DEFAULT: Ext = Ext {
        brand: Brand::DEFAULT,
        tools: &[],
        desktop_free: &[],
        commands: &[],
        private_rule: None,
        launch_refusal: None,
        instructions: "",
        skill: include_str!("../skill/SKILL.md"),
        session_end: None,
        session: None,
        headless_switch: None,
        former: None,
        install_env: None,
        install_flags: &[],
        add_to_path: true,
    };
}

static EXT: OnceLock<Ext> = OnceLock::new();
static DEFAULT: Ext = Ext::DEFAULT;

/// Set the extension (once; false when one was set already).
pub fn set(e: Ext) -> bool {
    EXT.set(e).is_ok()
}

/// The extension in force: the one set, else [`Ext::DEFAULT`].
pub fn ext() -> &'static Ext {
    EXT.get().unwrap_or(&DEFAULT)
}

/// The names in force: [`ext`]'s brand.
pub fn brand() -> &'static Brand {
    &ext().brand
}

/// `<PREFIX>_<name>` from the environment.
pub fn env_var(name: &str) -> Option<String> {
    std::env::var(brand().env(name)).ok()
}
