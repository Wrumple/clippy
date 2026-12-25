//! clippy: eyes and hands on the Windows desktop for AI agents.
//!
//! `clippy serve` speaks MCP over stdio (one JSON-RPC message per line); `clippy <tool>
//! [json | key=value ...]` runs one tool from a shell and prints its answer, so an agent with
//! no MCP server configured can use it through its shell. `clippy tools` lists them, `clippy
//! help <tool>` explains one and `clippy doctor` checks what they need on this PC.
//!
//! Apps run on a hidden desktop by default: the owner's screen, pointer and keyboard are not
//! used. What it never does: show, read or act on a private window ([`private`]: password
//! managers, a browser on the owner's own profile, apps listed as private), read a password
//! field (UIA IsPassword) or a clipboard the copying app marked private, or install a
//! low-level input hook.
//!
//! # Building on it
//!
//! A program built on this crate passes an [`ext::Ext`] to [`cli::main`]: its names
//! ([`ext::Brand`]), and tools, subcommands and privacy rules of its own. Everything not given
//! is [`ext::Ext::DEFAULT`]'s.
//!
//! ```no_run
//! use clippy_desktop::ext::{Brand, Ext};
//! use clippy_desktop::tools::{Ctx, R, Res, Tool, obj_free};
//! use serde_json::{Value, json};
//!
//! fn hello_schema() -> Value {
//!     obj_free(json!({"who": {"type": "string", "description": "a name; default world"}}), &[])
//! }
//!
//! fn hello(_ctx: &mut Ctx, args: &Value) -> R {
//!     let who = args.get("who").and_then(Value::as_str).unwrap_or("world");
//!     Ok(Res::text(format!("hello, {who}")))
//! }
//!
//! static TOOLS: &[Tool] = &[Tool {
//!     name: "hello",
//!     title: "Hello",
//!     summary: "say hello",
//!     description: "Says hello. The answer is one line.",
//!     help: "",
//!     examples: &["who=you"],
//!     read_only: true,
//!     destructive: false,
//!     schema: hello_schema,
//!     run: hello,
//! }];
//!
//! fn main() {
//!     clippy_desktop::cli::main(Ext {
//!         brand: Brand {
//!             product: "My Clippy",
//!             program: "my-clippy",
//!             env_prefix: "MY_CLIPPY",
//!             settings_dir: "MyClippy",
//!             bin_dir: r"MyClippy\bin",
//!             desktop: "MyClippyHeadless",
//!             temp_prefix: "my-clippy",
//!             server_name: "my-clippy",
//!             ..Brand::DEFAULT
//!         },
//!         tools: TOOLS,
//!         desktop_free: &["hello"],
//!         ..Ext::DEFAULT
//!     })
//! }
//! ```

pub mod cli;
pub mod doctor;
pub mod ext;
pub mod gate;
pub mod install;
// the session's state and what still works in it (pure; every platform)
pub mod lockstate;
pub mod mcp;
pub mod reader;
pub mod tools;
pub mod util;

#[cfg(windows)]
pub mod audio;
#[cfg(windows)]
pub mod browser;
#[cfg(windows)]
pub mod capture;
#[cfg(windows)]
pub mod cdp;
#[cfg(windows)]
pub mod clip;
#[cfg(windows)]
pub mod desktop;
#[cfg(windows)]
pub mod draw;
#[cfg(windows)]
pub mod ghost;
#[cfg(windows)]
pub mod grant;
#[cfg(windows)]
pub mod hinput;
#[cfg(windows)]
pub mod input;
#[cfg(all(test, windows))]
mod live_test;
#[cfg(windows)]
pub mod media;
#[cfg(windows)]
pub mod ocr;
#[cfg(windows)]
pub mod private;
#[cfg(windows)]
pub mod procs;
#[cfg(windows)]
pub mod share;
#[cfg(windows)]
pub mod signin;
#[cfg(windows)]
#[doc(hidden)]
pub mod testkit;
#[cfg(windows)]
pub mod uia;
#[cfg(windows)]
pub mod wait;
#[cfg(windows)]
pub mod web;
#[cfg(windows)]
pub mod wgc;
#[cfg(windows)]
pub mod win;
#[cfg(windows)]
pub mod worker;

/// This crate's version: what [`ext::Brand::DEFAULT`] reports.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
