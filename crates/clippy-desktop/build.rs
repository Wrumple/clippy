//! Media Foundation (`mfplat.dll`, `mfreadwrite.dll`) is loaded on first use, not when the
//! program starts: Windows N editions without the Media Feature Pack and Windows Server without
//! the Media Foundation feature have neither, and a load-time import of a missing DLL stops the
//! whole program before `main` (every tool, not only `record`). `media::mf_present` checks that
//! both load before the first Media Foundation call.
//!
//! Link arguments reach only the targets of this package (its bin and its tests): a program
//! built on the library repeats them in a build script of its own. MSVC's `link.exe` and LLVM's
//! `lld-link` read them alike; `/IGNORE:4199` quiets `link.exe` for a target that calls no
//! Media Foundation function (`lld-link` takes it and says nothing either way).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    for arg in [
        "/DELAYLOAD:mfplat.dll",
        "/DELAYLOAD:mfreadwrite.dll",
        "delayimp.lib",
        "/IGNORE:4199",
    ] {
        println!("cargo:rustc-link-arg={arg}");
    }
}
