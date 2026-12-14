//! The session's state (unlocked, locked, a screen saver, Windows' secure desktop, or a
//! disconnected Remote Desktop session) and what still works in it, desktop by desktop.
//!
//! What Windows allows while the session's own screen is not showing (the input desktop is not
//! `Default`, or the session has no screen at all):
//!
//! | | hidden desktop | ghost | real (and the AI session's own) |
//! |---|---|---|---|
//! | listing windows, launching | yes | yes | yes |
//! | UI Automation reads, its Invoke / Toggle / Value patterns | yes | yes | yes |
//! | a window's own picture (PrintWindow, Windows' window capture) | yes | yes | yes, when the window draws (never the screen in its place) |
//! | posted window messages | yes | yes | (not used on the real desktop) |
//! | a copy of the screen | (never) | (never) | NO: Windows shows its lock screen, or nothing |
//! | SendInput (the real pointer and keyboard) | (never) | (never) | NO: it goes to the lock screen or nowhere |
//!
//! A hidden desktop is never the input desktop, locked or not, so a lock changes nothing there.
//! [`check`] is that table; the words of each refusal name the exact cause (never a guess), and
//! [`elevated`] names a window that runs as administrator (UIPI), which is not a lock.

/// The session's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Unlocked,
    Locked,
    ScreenSaver,
    /// The session's Remote Desktop client went away: it has no screen.
    Disconnected,
    /// The session is unlocked but Windows' secure desktop is up (a permission prompt, Ctrl+Alt+Del).
    SecureDesktop,
}

impl State {
    /// From what Windows says: the session is disconnected (`WTSConnectState`); the input
    /// desktop's name (None: it can't be opened); the session's lock flag (`WTSSessionInfoEx`:
    /// Some(true) locked, Some(false) unlocked, None unread).
    pub fn of(disconnected: bool, input_desktop: Option<&str>, locked_flag: Option<bool>) -> State {
        if disconnected {
            return State::Disconnected;
        }
        match input_desktop {
            Some(n) if n.eq_ignore_ascii_case("Default") => State::Unlocked,
            Some(n) if n.eq_ignore_ascii_case("Screen-saver") => State::ScreenSaver,
            // Winlogon (or unreadable): the lock screen, unless the session says it is unlocked
            _ if locked_flag == Some(false) => State::SecureDesktop,
            _ => State::Locked,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            State::Unlocked => "unlocked",
            State::Locked => "locked",
            State::ScreenSaver => "screen saver",
            State::Disconnected => "disconnected",
            State::SecureDesktop => "secure desktop",
        }
    }

    /// Why the session's screen can't be seen or typed into now (None: unlocked).
    pub fn cause(self) -> Option<&'static str> {
        match self {
            State::Unlocked => None,
            State::Locked => {
                Some("the session is locked: Windows shows its lock screen, not the desktop")
            }
            State::ScreenSaver => Some("a screen saver is in front of the desktop"),
            State::Disconnected => {
                Some("the session is disconnected (its Remote Desktop closed), so it has no screen")
            }
            State::SecureDesktop => Some(
                "Windows' secure desktop is up (a permission prompt or Ctrl+Alt+Del), and no program can see or type into it",
            ),
        }
    }
}

/// Which desktop a call works on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Headless,
    Ghost,
    /// The AI's own Windows session: its own state counts.
    Session,
    Real,
}

/// What a call needs of Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    Listing,
    Launch,
    UiaRead,
    UiaAct,
    WindowPicture,
    PostedInput,
    ScreenPicture,
    RealInput,
}

/// What a screen copy can do instead.
pub const SCREEN_INSTEAD: &str = "A window can still be pictured (screenshot window=...; overview or apps lists them), read and acted on (ui_tree, act)";
/// What real input can do instead.
pub const INPUT_INSTEAD: &str = "act on an element still works (ui_tree or find_elements, then act ref=...): it goes through UI Automation, not the keyboard or pointer";

/// Whether `need` works on `mode` in `state`, or exactly why not.
pub fn check(mode: Mode, need: Need, state: State) -> Result<(), String> {
    let Some(cause) = state.cause() else {
        return Ok(());
    };
    match (mode, need) {
        (Mode::Real | Mode::Session, Need::ScreenPicture) => Err(format!(
            "{cause}, so the screen can't be copied. {SCREEN_INSTEAD}"
        )),
        (Mode::Real | Mode::Session, Need::RealInput) => Err(format!(
            "{cause}, so no keyboard or pointer input reaches it. {INPUT_INSTEAD}"
        )),
        _ => Ok(()),
    }
}

/// What Windows does to a Remote Desktop session's screen while the client's window is minimized.
pub const RDP_MINIMIZED: &str = "This is a Remote Desktop session, and Windows draws no screen for it while the Remote Desktop window is minimized (measured: the copy is refused while the session reads unlocked). On the PC that connects, RemoteDesktop_SuppressWhenMinimized = 2 (DWORD) under HKCU\\Software\\Microsoft\\Terminal Server Client keeps it drawing";

/// A screen copy that failed (`raw`: Windows' words), said by its cause. `remote`: this is a
/// Remote Desktop session (`SM_REMOTESESSION`).
pub fn screen_copy_failed(state: State, raw: &str, remote: bool) -> String {
    match state.cause() {
        Some(cause) => format!("{cause}, so the screen can't be copied. {SCREEN_INSTEAD}"),
        None if remote => format!("screen copy: {raw} {RDP_MINIMIZED}. {SCREEN_INSTEAD}"),
        None => format!("screen copy: {raw}"),
    }
}

/// A window on the real desktop that drew nothing of itself while the screen can't stand in
/// (`capture`: why Windows' own window capture gave nothing either).
pub fn window_picture_failed(state: State, capture: &str) -> String {
    let cause = state.cause().unwrap_or("the screen can't stand in for it");
    format!(
        "{cause}; the window drew nothing of itself and Windows' window capture gave nothing either ({capture}). ui_tree still reads it as text"
    )
}

/// A window that runs as administrator while this program does not (UIPI).
pub fn elevated(what: &str) -> String {
    format!(
        "{what} runs as administrator (or as another account) and this program does not: Windows (UIPI) keeps a program from picturing, reading or driving a window above its own level. It is not a lock. Ask the owner, or close it"
    )
}

/// SendInput that Windows took none of, said by its cause: the session's state, else an
/// administrator's window in front (`front_elevated`), else Windows' own refusal.
pub fn input_blocked(state: State, front_elevated: bool) -> String {
    match state.cause() {
        Some(cause) => {
            format!("{cause}, so no keyboard or pointer input reaches it. {INPUT_INSTEAD}")
        }
        None if front_elevated => elevated("the window in front"),
        None => "Windows took none of the input (it gave no reason)".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_STATES: [State; 5] = [
        State::Unlocked,
        State::Locked,
        State::ScreenSaver,
        State::Disconnected,
        State::SecureDesktop,
    ];
    const ALL_NEEDS: [Need; 8] = [
        Need::Listing,
        Need::Launch,
        Need::UiaRead,
        Need::UiaAct,
        Need::WindowPicture,
        Need::PostedInput,
        Need::ScreenPicture,
        Need::RealInput,
    ];

    #[test]
    fn the_state_comes_from_windows_answers() {
        assert_eq!(
            State::of(false, Some("Default"), Some(false)),
            State::Unlocked
        );
        assert_eq!(State::of(false, Some("default"), None), State::Unlocked);
        assert_eq!(
            State::of(false, Some("Winlogon"), Some(true)),
            State::Locked
        );
        assert_eq!(
            State::of(false, None, None),
            State::Locked,
            "unreadable is locked"
        );
        assert_eq!(
            State::of(false, Some("Winlogon"), Some(false)),
            State::SecureDesktop,
            "a permission prompt is not a lock"
        );
        assert_eq!(
            State::of(false, Some("Screen-saver"), Some(false)),
            State::ScreenSaver
        );
        // a disconnected session wins over whatever its desktop says
        assert_eq!(
            State::of(true, Some("Default"), Some(false)),
            State::Disconnected
        );
        assert_eq!(State::of(true, None, None), State::Disconnected);
    }

    #[test]
    fn unlocked_everything_works_everywhere() {
        for mode in [Mode::Headless, Mode::Ghost, Mode::Session, Mode::Real] {
            for need in ALL_NEEDS {
                assert_eq!(
                    check(mode, need, State::Unlocked),
                    Ok(()),
                    "{mode:?} {need:?}"
                );
            }
        }
    }

    #[test]
    fn locked_only_the_screen_and_real_input_stop_and_only_on_the_real_desktop() {
        for state in ALL_STATES.into_iter().filter(|s| *s != State::Unlocked) {
            for need in ALL_NEEDS {
                for mode in [Mode::Headless, Mode::Ghost] {
                    assert_eq!(
                        check(mode, need, state),
                        Ok(()),
                        "a hidden desktop is never the input desktop: {mode:?} {need:?} {state:?}"
                    );
                }
                for mode in [Mode::Real, Mode::Session] {
                    let r = check(mode, need, state);
                    match need {
                        Need::ScreenPicture => {
                            let e = r.unwrap_err();
                            assert!(
                                e.starts_with(state.cause().unwrap())
                                    && e.contains("screenshot window="),
                                "{e}"
                            );
                        }
                        Need::RealInput => {
                            let e = r.unwrap_err();
                            assert!(
                                e.starts_with(state.cause().unwrap()) && e.contains("act ref="),
                                "{e}"
                            );
                        }
                        _ => assert_eq!(r, Ok(()), "{mode:?} {need:?} {state:?}"),
                    }
                }
            }
        }
    }

    #[test]
    fn every_refusal_names_its_cause_never_a_guess() {
        for state in ALL_STATES {
            for text in [
                screen_copy_failed(state, "Access is denied.", false),
                screen_copy_failed(state, "Access is denied.", true),
                window_picture_failed(state, "no frame"),
                input_blocked(state, false),
            ] {
                assert!(!text.contains('?'), "{text}");
            }
        }
        assert_eq!(
            screen_copy_failed(State::Unlocked, "Access is denied.", false),
            "screen copy: Access is denied."
        );
        // measured 2026-12-14: an unlocked Remote Desktop session whose client draws nothing
        let rdp = screen_copy_failed(State::Unlocked, "Access is denied.", true);
        assert!(
            rdp.starts_with("screen copy: Access is denied. This is a Remote Desktop session")
                && rdp.contains("RemoteDesktop_SuppressWhenMinimized"),
            "{rdp}"
        );
        assert!(
            screen_copy_failed(State::Disconnected, "x", true)
                .starts_with("the session is disconnected")
        );
        assert!(
            input_blocked(State::Unlocked, true)
                .starts_with("the window in front runs as administrator")
        );
        assert!(
            input_blocked(State::Locked, true).starts_with("the session is locked"),
            "the lock is the cause when both"
        );
        assert!(
            elevated("Task Manager").contains("UIPI") && elevated("x").contains("It is not a lock")
        );
    }
}
