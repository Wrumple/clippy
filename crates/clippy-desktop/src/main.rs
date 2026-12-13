//! `clippy`: the tools with no extension (see the library's `cli`).

fn main() {
    clippy_desktop::cli::main(clippy_desktop::ext::Ext::DEFAULT)
}
