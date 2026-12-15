use std::ffi::OsString;
use std::io::{IsTerminal, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use crate::app::App;
use crate::command::path::resolve_path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CopyMethod {
    Native,
    Osc52,
    Tmux,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TargetOs {
    MacOs,
    Other,
}

impl TargetOs {
    fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Other
        }
    }
}

pub fn run(app: &mut App, args: &[String]) -> bool {
    run_with(app, args, copy_to_clipboard)
}

fn run_with<C>(app: &mut App, args: &[String], copy: C) -> bool
where
    C: FnOnce(&str) -> Result<CopyMethod, &'static str>,
{
    if args.len() > 1 {
        app.status_message = "yank: too many arguments".to_string();
        return false;
    }

    let path = if args.is_empty() {
        let Some(entry) = app.selected_entry().cloned() else {
            app.status_message = "yank: no selection".to_string();
            return false;
        };
        entry.path
    } else {
        let resolved = match resolve_path(&app.current_dir, &args[0]) {
            Ok(p) => normalize_lexically(&p),
            Err(err) => {
                app.status_message = format!("yank: {}", err);
                return false;
            }
        };
        if std::fs::symlink_metadata(&resolved).is_err() {
            app.status_message =
                format!("yank: no such file or directory: {}", args[0].trim());
            return false;
        }
        resolved
    };

    let path_str = shell_escape_path(&path);
    match copy(&path_str) {
        Ok(CopyMethod::Native) => {
            app.status_message = format!("yanked: {}", path_str);
        }
        Ok(CopyMethod::Osc52) => {
            app.status_message = format!("yanked (osc52): {}", path_str);
        }
        Ok(CopyMethod::Tmux) => {
            app.status_message = format!("yanked (tmux): {}", path_str);
        }
        Err(reason) => {
            app.status_message = format!("yank: {}", reason);
        }
    }
    false
}

/// Removes `.` and resolves `..` without touching the filesystem,
/// so symlinks stay as the user typed them.
fn normalize_lexically(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() && !out.has_root() {
                    out.push(component);
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// Escapes a path so it pastes into a POSIX shell (bash/zsh) as one word.
/// Shell special characters get a backslash; control characters and bytes
/// that are not valid UTF-8 use `$'\xNN'` quoting.
fn shell_escape_path(path: &Path) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        shell_escape_bytes(path.as_os_str().as_bytes())
    }
    #[cfg(not(unix))]
    {
        shell_escape_bytes(path.to_string_lossy().as_bytes())
    }
}

fn shell_escape_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            match c {
                '\n' => out.push_str("$'\\n'"),
                '\t' => out.push_str("$'\\t'"),
                c if c.is_control() => {
                    let mut buf = [0u8; 4];
                    for b in c.encode_utf8(&mut buf).bytes() {
                        out.push_str(&format!("$'\\x{:02x}'", b));
                    }
                }
                c if is_shell_special(c) => {
                    out.push('\\');
                    out.push(c);
                }
                c => out.push(c),
            }
        }
        for b in chunk.invalid() {
            out.push_str(&format!("$'\\x{:02x}'", b));
        }
    }
    out
}

fn is_shell_special(c: char) -> bool {
    matches!(
        c,
        ' ' | '\'' | '"' | '`' | '$' | '\\' | '!' | '&' | ';' | '|' | '<' | '>' | '(' | ')'
            | '[' | ']' | '{' | '}' | '*' | '?' | '#' | '~' | '^'
    )
}

fn copy_to_clipboard(text: &str) -> Result<CopyMethod, &'static str> {
    let mut stdout = std::io::stdout();
    let is_tty = stdout.is_terminal();
    copy_to_clipboard_with(
        text,
        TargetOs::current(),
        is_tty,
        |k| std::env::var_os(k),
        run_clipboard_tool,
        &mut stdout,
    )
}

fn copy_to_clipboard_with<F, R, W>(
    text: &str,
    os: TargetOs,
    is_tty: bool,
    get_env: F,
    mut run_tool: R,
    writer: &mut W,
) -> Result<CopyMethod, &'static str>
where
    F: Fn(&str) -> Option<OsString>,
    R: FnMut(&str, &[&str], &str) -> Result<(), &'static str>,
    W: Write,
{
    let is_ssh = is_ssh_session_with_env(&get_env);
    let is_rex = is_rex_session_with_env(&get_env);
    let has_wayland = has_non_empty_env(&get_env, "WAYLAND_DISPLAY");
    let has_x11 = has_non_empty_env(&get_env, "DISPLAY");
    let in_tmux = has_non_empty_env(&get_env, "TMUX");
    let terminal_usable = is_tty && !is_dumb_term(&get_env);

    // Over SSH, a clipboard tool on this host (xclip with a forwarded or
    // inherited DISPLAY, wl-copy, ...) writes to the remote machine's
    // clipboard, not the one in front of the user. Go through the terminal
    // first and keep the tools only as a last resort.
    //
    // Rex (Superlogical) runs panes under its own server, so the user may be
    // on another Mac even though no SSH variables are set, and pbcopy can land
    // on a pasteboard the user never sees. Treat it like SSH.
    let terminal_first = (is_ssh || is_rex) && terminal_usable;
    let terminal_error = if terminal_first {
        match copy_via_terminal(text, in_tmux, &mut run_tool, writer) {
            Ok(method) => return Ok(method),
            Err(e) => Some(e),
        }
    } else {
        None
    };

    for (program, args) in native_clipboard_tools(os, is_ssh, has_wayland, has_x11) {
        if run_tool(program, args, text).is_ok() {
            return Ok(CopyMethod::Native);
        }
    }

    if let Some(e) = terminal_error {
        return Err(e);
    }

    if !terminal_usable {
        return Err("clipboard unavailable");
    }

    copy_via_terminal(text, in_tmux, &mut run_tool, writer)
}

/// Sends `text` to the terminal emulator's clipboard with OSC 52.
///
/// Inside tmux both routes are used, because neither can report whether the
/// outer terminal received the text:
/// - `tmux load-buffer -w` (tmux 3.2+) forwards OSC 52 only when tmux knows the
///   outer terminal supports it (the `clipboard` terminal feature, on for
///   `xterm*` by default), and exits 0 either way.
/// - A DCS-wrapped OSC 52 reaches the outer terminal only with
///   `allow-passthrough on`; otherwise tmux drops it silently.
fn copy_via_terminal<R, W>(
    text: &str,
    in_tmux: bool,
    run_tool: &mut R,
    writer: &mut W,
) -> Result<CopyMethod, &'static str>
where
    R: FnMut(&str, &[&str], &str) -> Result<(), &'static str>,
    W: Write,
{
    if !in_tmux {
        write_osc52(writer, text, false)?;
        return Ok(CopyMethod::Osc52);
    }

    let loaded = run_tool("tmux", &["load-buffer", "-w", "-"], text).is_ok();
    let written = write_osc52(writer, text, true);
    match (loaded, written) {
        (true, _) | (false, Ok(())) => Ok(CopyMethod::Tmux),
        (false, Err(e)) => Err(e),
    }
}

fn native_clipboard_tools(
    os: TargetOs,
    is_ssh: bool,
    has_wayland: bool,
    has_x11: bool,
) -> Vec<(&'static str, &'static [&'static str])> {
    let mut tools: Vec<(&'static str, &'static [&'static str])> = Vec::new();
    match os {
        TargetOs::MacOs => {
            if !is_ssh {
                tools.push(("pbcopy", &[]));
            }
        }
        TargetOs::Other => {
            if has_wayland {
                tools.push(("wl-copy", &[]));
            }
            if has_x11 {
                tools.push(("xclip", &["-selection", "clipboard"]));
                tools.push(("xsel", &["--clipboard", "--input"]));
            }
            if !is_ssh {
                tools.push(("pbcopy", &[]));
            }
        }
    }
    tools
}

fn has_non_empty_env<F>(get_env: &F, key: &str) -> bool
where
    F: Fn(&str) -> Option<OsString>,
{
    get_env(key).is_some_and(|v| !v.is_empty())
}

fn is_ssh_session_with_env<F>(get_env: F) -> bool
where
    F: Fn(&str) -> Option<OsString>,
{
    has_non_empty_env(&get_env, "SSH_CONNECTION")
        || has_non_empty_env(&get_env, "SSH_CLIENT")
        || has_non_empty_env(&get_env, "SSH_TTY")
}

fn is_rex_session_with_env<F>(get_env: &F) -> bool
where
    F: Fn(&str) -> Option<OsString>,
{
    get_env("TERM_PROGRAM").is_some_and(|v| v == "rex")
        || has_non_empty_env(get_env, "REX_SERVER")
}

fn is_dumb_term<F>(get_env: &F) -> bool
where
    F: Fn(&str) -> Option<OsString>,
{
    get_env("TERM").is_some_and(|v| v == "dumb")
}

fn build_osc52_sequence(text: &str, tmux_passthrough: bool) -> String {
    let encoded = base64_encode(text.as_bytes());
    if tmux_passthrough {
        format!("\x1bPtmux;\x1b\x1b]52;c;{}\x07\x1b\\", encoded)
    } else {
        format!("\x1b]52;c;{}\x07", encoded)
    }
}

fn write_osc52<W: Write>(
    writer: &mut W,
    text: &str,
    tmux_passthrough: bool,
) -> Result<(), &'static str> {
    let seq = build_osc52_sequence(text, tmux_passthrough);
    writer
        .write_all(seq.as_bytes())
        .and_then(|()| writer.flush())
        .map_err(|_| "osc52: write failed")
}

fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn run_clipboard_tool(program: &str, args: &[&str], text: &str) -> Result<(), &'static str> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "clipboard unavailable")?;

    let write_result = if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(text.as_bytes())
    } else {
        Ok(())
    };

    let status = child.wait().map_err(|_| "failed to copy")?;
    if write_result.is_ok() && status.success() {
        Ok(())
    } else {
        Err("failed to copy")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;

    #[test]
    fn yank_returns_false_and_sets_no_selection() {
        let mut app = App::new();
        app.entries = vec![];
        app.selected_index = 0;

        let quit = run(&mut app, &[]);

        assert!(!quit);
        assert_eq!(app.status_message, "yank: no selection");
    }

    #[test]
    fn yank_rejects_multiple_args() {
        let mut app = App::new();

        let quit = run(&mut app, &["a".to_string(), "b".to_string()]);

        assert!(!quit);
        assert_eq!(app.status_message, "yank: too many arguments");
    }

    fn esc(s: &str) -> String {
        shell_escape_path(Path::new(s))
    }

    #[test]
    fn escape_leaves_plain_path_unchanged() {
        assert_eq!(esc("/Users/me/Documents/report.txt"), "/Users/me/Documents/report.txt");
        assert_eq!(esc("/tmp/日本語-file_1.2+x@y,z=w%"), "/tmp/日本語-file_1.2+x@y,z=w%");
    }

    #[test]
    fn escape_backslashes_spaces() {
        assert_eq!(
            esc("/Users/me/My Documents/report.txt"),
            "/Users/me/My\\ Documents/report.txt"
        );
    }

    #[test]
    fn escape_backslashes_shell_special_chars() {
        assert_eq!(esc("/tmp/a'b\"c$d`e"), "/tmp/a\\'b\\\"c\\$d\\`e");
        assert_eq!(esc("/tmp/x (1)&y;z|w"), "/tmp/x\\ \\(1\\)\\&y\\;z\\|w");
        assert_eq!(esc("/tmp/*?[a]{b}!#~^<>\\"), "/tmp/\\*\\?\\[a\\]\\{b\\}\\!\\#\\~\\^\\<\\>\\\\");
    }

    #[test]
    fn escape_uses_ansi_c_quoting_for_control_chars() {
        assert_eq!(esc("/tmp/a\nb\tc"), "/tmp/a$'\\n'b$'\\t'c");
        assert_eq!(esc("/tmp/a\x07b"), "/tmp/a$'\\x07'b");
    }

    #[cfg(unix)]
    #[test]
    fn escape_keeps_non_utf8_bytes() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        let path = Path::new(OsStr::from_bytes(b"/tmp/caf\xe9 x"));
        assert_eq!(shell_escape_path(path), "/tmp/caf$'\\xe9'\\ x");
    }

    #[test]
    fn normalize_resolves_dot_and_dotdot() {
        assert_eq!(
            normalize_lexically(Path::new("/a/b/./../c/./d")),
            PathBuf::from("/a/c/d")
        );
        assert_eq!(normalize_lexically(Path::new("/../a")), PathBuf::from("/a"));
    }

    #[test]
    fn yank_rejects_missing_path_argument() {
        let mut app = App::new();
        app.current_dir = std::env::temp_dir();

        let quit = run(&mut app, &["definitely-missing-yank-target-xyz".to_string()]);

        assert!(!quit);
        assert_eq!(
            app.status_message,
            "yank: no such file or directory: definitely-missing-yank-target-xyz"
        );
    }

    #[test]
    fn clipboard_tool_unavailable_returns_error() {
        let result = run_clipboard_tool("definitely-not-a-real-clipboard-tool-xyz", &[], "test");
        assert_eq!(result, Err("clipboard unavailable"));
    }

    #[test]
    fn native_tools_selection_on_linux() {
        let names = |is_ssh, has_wayland, has_x11| {
            native_clipboard_tools(TargetOs::Other, is_ssh, has_wayland, has_x11)
                .into_iter()
                .map(|(name, _)| name)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(false, true, true),
            ["wl-copy", "xclip", "xsel", "pbcopy"]
        );
        assert_eq!(names(false, true, false), ["wl-copy", "pbcopy"]);
        assert_eq!(names(false, false, true), ["xclip", "xsel", "pbcopy"]);
        assert_eq!(names(false, false, false), ["pbcopy"]);
        assert_eq!(names(true, false, false), Vec::<&str>::new());
        assert_eq!(names(true, false, true), ["xclip", "xsel"]);
        assert_eq!(names(true, true, false), ["wl-copy"]);
    }

    #[test]
    fn native_tools_selection_on_macos_skips_pbcopy_over_ssh() {
        let names = |is_ssh| {
            native_clipboard_tools(TargetOs::MacOs, is_ssh, false, false)
                .into_iter()
                .map(|(name, _)| name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(false), ["pbcopy"]);
        assert_eq!(names(true), Vec::<&str>::new());
    }

    #[test]
    fn base64_encode_basic() {
        assert_eq!(base64_encode(b"Hello"), "SGVsbG8=");
        assert_eq!(base64_encode(b"Hello, World!"), "SGVsbG8sIFdvcmxkIQ==");
        assert_eq!(base64_encode(b""), "");
    }

    #[test]
    fn osc52_sequence_plain_and_tmux_passthrough() {
        assert_eq!(
            build_osc52_sequence("/tmp/foo", false),
            "\x1b]52;c;L3RtcC9mb28=\x07"
        );
        assert_eq!(
            build_osc52_sequence("/tmp/foo", true),
            "\x1bPtmux;\x1b\x1b]52;c;L3RtcC9mb28=\x07\x1b\\"
        );
    }

    #[test]
    fn ssh_detection_no_vars_returns_false() {
        assert!(!is_ssh_session_with_env(|_| None));
        assert!(!is_ssh_session_with_env(|_| Some(OsString::new())));
    }

    #[test]
    fn ssh_detection_uses_ssh_connection() {
        assert!(is_ssh_session_with_env(|k| {
            if k == "SSH_CONNECTION" { Some("10.0.0.1 12345 10.0.0.2 22".into()) } else { None }
        }));
    }

    #[test]
    fn ssh_detection_falls_back_to_ssh_client() {
        assert!(is_ssh_session_with_env(|k| {
            if k == "SSH_CLIENT" { Some("10.0.0.1 12345 22".into()) } else { None }
        }));
    }

    #[test]
    fn ssh_detection_falls_back_to_ssh_tty() {
        assert!(is_ssh_session_with_env(|k| {
            if k == "SSH_TTY" { Some("/dev/pts/0".into()) } else { None }
        }));
    }

    fn env_from<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
        move |key| {
            vars.iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| OsString::from(*v))
        }
    }

    #[test]
    fn local_linux_without_tools_falls_back_to_osc52() {
        let mut called = Vec::new();
        let mut out = Vec::new();

        let result = copy_to_clipboard_with(
            "/tmp/foo",
            TargetOs::Other,
            true,
            env_from(&[("TERM", "xterm-256color")]),
            |prog, args, _| {
                called.push((
                    prog.to_string(),
                    args.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                ));
                Err("clipboard unavailable")
            },
            &mut out,
        );

        assert_eq!(result, Ok(CopyMethod::Osc52));
        assert_eq!(called.len(), 1);
        assert_eq!(called[0].0, "pbcopy");
        assert_eq!(out, b"\x1b]52;c;L3RtcC9mb28=\x07");
    }

    #[test]
    fn local_linux_with_working_tool_returns_native_without_osc52() {
        let mut out = Vec::new();

        let result = copy_to_clipboard_with(
            "/tmp/foo",
            TargetOs::Other,
            true,
            env_from(&[("WAYLAND_DISPLAY", "wayland-0")]),
            |prog, _, _| {
                if prog == "wl-copy" {
                    Ok(())
                } else {
                    Err("clipboard unavailable")
                }
            },
            &mut out,
        );

        assert_eq!(result, Ok(CopyMethod::Native));
        assert!(out.is_empty());
    }

    #[test]
    fn local_macos_falls_back_to_osc52_when_pbcopy_fails() {
        let mut out = Vec::new();

        let result = copy_to_clipboard_with(
            "/tmp/foo",
            TargetOs::MacOs,
            true,
            env_from(&[("TERM", "xterm-256color")]),
            |_, _, _| Err("clipboard unavailable"),
            &mut out,
        );

        assert_eq!(result, Ok(CopyMethod::Osc52));
        assert_eq!(out, b"\x1b]52;c;L3RtcC9mb28=\x07");
    }

    #[test]
    fn ssh_macos_skips_pbcopy_and_uses_osc52() {
        let mut called = Vec::new();
        let mut out = Vec::new();

        let result = copy_to_clipboard_with(
            "/tmp/foo",
            TargetOs::MacOs,
            true,
            env_from(&[
                ("SSH_CONNECTION", "10.0.0.1 12345 10.0.0.2 22"),
                ("TERM", "xterm-256color"),
            ]),
            |prog, _, _| {
                called.push(prog.to_string());
                Ok(())
            },
            &mut out,
        );

        assert_eq!(result, Ok(CopyMethod::Osc52));
        assert!(called.is_empty());
        assert_eq!(out, b"\x1b]52;c;L3RtcC9mb28=\x07");
    }

    #[test]
    fn rex_macos_skips_pbcopy_and_uses_osc52() {
        for env in [
            &[("TERM_PROGRAM", "rex"), ("TERM", "xterm-256color")][..],
            &[("REX_SERVER", "/tmp/rex.sock"), ("TERM", "xterm-256color")][..],
        ] {
            let mut called = Vec::new();
            let mut out = Vec::new();

            let result = copy_to_clipboard_with(
                "/tmp/foo",
                TargetOs::MacOs,
                true,
                env_from(env),
                |prog, _, _| {
                    called.push(prog.to_string());
                    Ok(())
                },
                &mut out,
            );

            assert_eq!(result, Ok(CopyMethod::Osc52));
            assert!(called.is_empty());
            assert_eq!(out, b"\x1b]52;c;L3RtcC9mb28=\x07");
        }
    }

    #[test]
    fn tmux_uses_load_buffer_w_and_dcs_passthrough_together() {
        let mut called = Vec::new();
        let mut out = Vec::new();

        let result = copy_to_clipboard_with(
            "/tmp/foo",
            TargetOs::Other,
            true,
            env_from(&[
                ("SSH_CONNECTION", "10.0.0.1 12345 10.0.0.2 22"),
                ("TMUX", "/tmp/tmux-1000/default,123,0"),
                ("TERM", "tmux-256color"),
            ]),
            |prog, args, text| {
                called.push((
                    prog.to_string(),
                    args.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                    text.to_string(),
                ));
                if prog == "tmux" {
                    Ok(())
                } else {
                    Err("clipboard unavailable")
                }
            },
            &mut out,
        );

        assert_eq!(result, Ok(CopyMethod::Tmux));
        assert_eq!(
            called,
            vec![(
                "tmux".to_string(),
                vec!["load-buffer".to_string(), "-w".to_string(), "-".to_string()],
                "/tmp/foo".to_string(),
            )]
        );
        assert_eq!(out, b"\x1bPtmux;\x1b\x1b]52;c;L3RtcC9mb28=\x07\x1b\\");
    }

    #[test]
    fn tmux_falls_back_to_dcs_passthrough_when_load_buffer_fails() {
        let mut called = Vec::new();
        let mut out = Vec::new();

        let result = copy_to_clipboard_with(
            "/tmp/foo",
            TargetOs::MacOs,
            true,
            env_from(&[
                ("SSH_CONNECTION", "10.0.0.1 12345 10.0.0.2 22"),
                ("TMUX", "/tmp/tmux-501/default,456,0"),
                ("TERM", "tmux-256color"),
            ]),
            |prog, _, _| {
                called.push(prog.to_string());
                Err("failed to copy")
            },
            &mut out,
        );

        assert_eq!(result, Ok(CopyMethod::Tmux));
        assert_eq!(called, vec!["tmux".to_string()]);
        assert_eq!(out, b"\x1bPtmux;\x1b\x1b]52;c;L3RtcC9mb28=\x07\x1b\\");
    }

    #[test]
    fn local_tmux_still_uses_native_tool_first_when_available() {
        let mut called = Vec::new();
        let mut out = Vec::new();

        let result = copy_to_clipboard_with(
            "/tmp/foo",
            TargetOs::MacOs,
            true,
            env_from(&[
                ("TMUX", "/tmp/tmux-501/default,456,0"),
                ("TERM", "tmux-256color"),
            ]),
            |prog, _, _| {
                called.push(prog.to_string());
                if prog == "pbcopy" {
                    Ok(())
                } else {
                    Err("clipboard unavailable")
                }
            },
            &mut out,
        );

        assert_eq!(result, Ok(CopyMethod::Native));
        assert_eq!(called, vec!["pbcopy".to_string()]);
        assert!(out.is_empty());
    }

    #[test]
    fn ssh_with_display_uses_osc52_instead_of_remote_clipboard_tool() {
        let mut called = Vec::new();
        let mut out = Vec::new();

        let result = copy_to_clipboard_with(
            "/tmp/foo",
            TargetOs::Other,
            true,
            env_from(&[
                ("SSH_CONNECTION", "10.0.0.1 12345 10.0.0.2 22"),
                ("DISPLAY", "localhost:10.0"),
                ("WAYLAND_DISPLAY", "wayland-0"),
                ("TERM", "xterm-256color"),
            ]),
            |prog, _, _| {
                called.push(prog.to_string());
                Ok(())
            },
            &mut out,
        );

        assert_eq!(result, Ok(CopyMethod::Osc52));
        assert!(called.is_empty());
        assert_eq!(out, b"\x1b]52;c;L3RtcC9mb28=\x07");
    }

    #[test]
    fn terminal_first_falls_back_to_native_tool_when_terminal_write_fails() {
        for (os, env, tool) in [
            (
                TargetOs::Other,
                &[
                    ("SSH_CONNECTION", "10.0.0.1 12345 10.0.0.2 22"),
                    ("DISPLAY", "localhost:10.0"),
                    ("TERM", "xterm-256color"),
                ][..],
                "xclip",
            ),
            (
                TargetOs::MacOs,
                &[("TERM_PROGRAM", "rex"), ("TERM", "xterm-256color")][..],
                "pbcopy",
            ),
        ] {
            let mut called = Vec::new();
            let mut err_writer = FlushCountingWriter {
                buf: Vec::new(),
                flushes: 0,
                fail_flush: true,
            };

            let result = copy_to_clipboard_with(
                "/tmp/foo",
                os,
                true,
                env_from(env),
                |prog, _, _| {
                    called.push(prog.to_string());
                    if prog == tool {
                        Ok(())
                    } else {
                        Err("clipboard unavailable")
                    }
                },
                &mut err_writer,
            );

            assert_eq!(result, Ok(CopyMethod::Native));
            assert_eq!(called, vec![tool.to_string()]);
        }
    }

    #[test]
    fn terminal_first_reports_terminal_error_when_no_native_tool_works() {
        let mut called = Vec::new();
        let mut err_writer = FlushCountingWriter {
            buf: Vec::new(),
            flushes: 0,
            fail_flush: true,
        };

        let result = copy_to_clipboard_with(
            "/tmp/foo",
            TargetOs::MacOs,
            true,
            env_from(&[
                ("SSH_CONNECTION", "10.0.0.1 12345 10.0.0.2 22"),
                ("TERM", "xterm-256color"),
            ]),
            |prog, _, _| {
                called.push(prog.to_string());
                Err("clipboard unavailable")
            },
            &mut err_writer,
        );

        assert_eq!(result, Err("osc52: write failed"));
        assert!(called.is_empty());
    }

    #[test]
    fn ssh_without_terminal_still_tries_remote_clipboard_tool() {
        let mut called = Vec::new();
        let mut out = Vec::new();

        let result = copy_to_clipboard_with(
            "/tmp/foo",
            TargetOs::Other,
            false,
            env_from(&[
                ("SSH_CONNECTION", "10.0.0.1 12345 10.0.0.2 22"),
                ("DISPLAY", "localhost:10.0"),
            ]),
            |prog, _, _| {
                called.push(prog.to_string());
                if prog == "xclip" {
                    Ok(())
                } else {
                    Err("clipboard unavailable")
                }
            },
            &mut out,
        );

        assert_eq!(result, Ok(CopyMethod::Native));
        assert_eq!(called, vec!["xclip".to_string()]);
        assert!(out.is_empty());
    }

    #[test]
    fn tmux_reports_error_only_when_both_routes_fail() {
        let mut err_writer = FlushCountingWriter {
            buf: Vec::new(),
            flushes: 0,
            fail_flush: true,
        };

        let result = copy_to_clipboard_with(
            "/tmp/foo",
            TargetOs::Other,
            true,
            env_from(&[
                ("TMUX", "/tmp/tmux-1000/default,123,0"),
                ("TERM", "tmux-256color"),
            ]),
            |_, _, _| Err("failed to copy"),
            &mut err_writer,
        );

        assert_eq!(result, Err("osc52: write failed"));
    }

    #[test]
    fn non_tty_or_dumb_term_rejects_osc52_fallback() {
        let mut called = Vec::new();
        let mut out = Vec::new();

        let non_tty = copy_to_clipboard_with(
            "/tmp/foo",
            TargetOs::Other,
            false,
            env_from(&[
                ("SSH_CONNECTION", "10.0.0.1 12345 10.0.0.2 22"),
                ("TMUX", "/tmp/tmux-1000/default,123,0"),
                ("TERM", "tmux-256color"),
            ]),
            |prog, _, _| {
                called.push(prog.to_string());
                Ok(())
            },
            &mut out,
        );
        assert_eq!(non_tty, Err("clipboard unavailable"));
        assert!(called.is_empty());
        assert!(out.is_empty());

        let dumb = copy_to_clipboard_with(
            "/tmp/foo",
            TargetOs::Other,
            true,
            env_from(&[
                ("SSH_CONNECTION", "10.0.0.1 12345 10.0.0.2 22"),
                ("TERM", "dumb"),
            ]),
            |_, _, _| Err("clipboard unavailable"),
            &mut out,
        );
        assert_eq!(dumb, Err("clipboard unavailable"));
        assert!(out.is_empty());
    }

    struct FlushCountingWriter {
        buf: Vec<u8>,
        flushes: usize,
        fail_flush: bool,
    }

    impl Write for FlushCountingWriter {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.buf.extend_from_slice(data);
            Ok(data.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            self.flushes += 1;
            if self.fail_flush {
                Err(std::io::Error::other("flush error"))
            } else {
                Ok(())
            }
        }
    }

    #[test]
    fn write_osc52_flushes_and_reports_flush_errors() {
        let mut ok_writer = FlushCountingWriter {
            buf: Vec::new(),
            flushes: 0,
            fail_flush: false,
        };
        assert_eq!(write_osc52(&mut ok_writer, "/tmp/foo", false), Ok(()));
        assert_eq!(ok_writer.flushes, 1);
        assert_eq!(ok_writer.buf, b"\x1b]52;c;L3RtcC9mb28=\x07");

        let mut err_writer = FlushCountingWriter {
            buf: Vec::new(),
            flushes: 0,
            fail_flush: true,
        };
        assert_eq!(
            write_osc52(&mut err_writer, "/tmp/foo", false),
            Err("osc52: write failed")
        );
    }

    #[test]
    fn run_with_formats_status_message_for_native_osc52_and_error() {
        let base = std::env::temp_dir().join(format!(
            "minimum-viewer-yank-status-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).expect("create base dir");
        let file = base.join("sample file.txt");
        std::fs::write(&file, "x").expect("write file");
        let expected_escaped = shell_escape_path(&file);

        let mut app = App::new();
        app.current_dir = base.clone();
        app.reload_entries();
        app.selected_index = app
            .entries
            .iter()
            .position(|e| e.name == "sample file.txt")
            .expect("sample file.txt must be present");

        assert!(!run_with(&mut app, &[], |_| Ok(CopyMethod::Native)));
        assert_eq!(app.status_message, format!("yanked: {}", expected_escaped));

        assert!(!run_with(&mut app, &[], |_| Ok(CopyMethod::Osc52)));
        assert_eq!(
            app.status_message,
            format!("yanked (osc52): {}", expected_escaped)
        );

        assert!(!run_with(&mut app, &[], |_| Ok(CopyMethod::Tmux)));
        assert_eq!(
            app.status_message,
            format!("yanked (tmux): {}", expected_escaped)
        );

        assert!(!run_with(&mut app, &[], |_| Err("clipboard unavailable")));
        assert_eq!(app.status_message, "yank: clipboard unavailable");

        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn yank_file_copies_path_and_sets_yanked_message() {
        let base = std::env::temp_dir().join(format!(
            "minimum-viewer-yank-file-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).expect("create base dir");
        let file = base.join("sample.txt");
        std::fs::write(&file, "x").expect("write file");

        let mut app = App::new();
        app.current_dir = base.clone();
        app.reload_entries();
        app.selected_index = app
            .entries
            .iter()
            .position(|e| e.name == "sample.txt")
            .expect("sample.txt must be present");

        let mut copied = None;
        let quit = run_with(&mut app, &[], |text| {
            copied = Some(text.to_string());
            Ok(CopyMethod::Native)
        });

        let expected = shell_escape_path(&file);
        assert!(!quit);
        assert_eq!(copied.as_deref(), Some(expected.as_str()));
        assert_eq!(app.status_message, format!("yanked: {}", expected));

        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn yank_directory_copies_path_and_sets_yanked_message() {
        let base = std::env::temp_dir().join(format!(
            "minimum-viewer-yank-dir-{}",
            std::process::id()
        ));
        let subdir = base.join("mydir");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&subdir).expect("create subdir");

        let mut app = App::new();
        app.current_dir = base.clone();
        app.reload_entries();
        app.selected_index = app
            .entries
            .iter()
            .position(|e| e.name == "mydir")
            .expect("mydir must be present");

        let mut copied = None;
        let quit = run_with(&mut app, &[], |text| {
            copied = Some(text.to_string());
            Ok(CopyMethod::Native)
        });

        let expected = shell_escape_path(&subdir);
        assert!(!quit);
        assert_eq!(copied.as_deref(), Some(expected.as_str()));
        assert_eq!(app.status_message, format!("yanked: {}", expected));

        let _ = std::fs::remove_dir_all(base);
    }
}
