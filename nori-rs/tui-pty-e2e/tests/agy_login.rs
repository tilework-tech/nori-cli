//! `/login` for Antigravity, driven against a synthetic `agy`.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use tui_pty_e2e::Key;
use tui_pty_e2e::SessionConfig;
use tui_pty_e2e::TIMEOUT;
use tui_pty_e2e::TuiSession;

/// `agy acp` is the mock agent. `agy login --no-browser` prints a link as
/// long as the real one and the prompts agy 1.6.6 prints, and accepts the code
/// `4/good`.
const AGY: &str = r#"#!/bin/sh
[ "$1" = acp ] && exec "$MOCK_ACP_AGENT_BIN"
[ "$*" = "login --no-browser" ] || exit 64
printf 'Open this URL in a browser to sign in with Google:\n\n  %s\n\n' "$SIGN_IN_LINK"
printf 'Paste the authorization code (or full callback URL) and press Enter:\n'
read -r code
[ "$code" = 4/good ] || { echo 'Error: token exchange failed' >&2; exit 1; }
printf 'Select a plan for dev@example.com:\n  1. Example Teams\n'
printf 'Enter plan number (1-1, or q to cancel): '
read -r plan
[ "$plan" = 1 ] || { echo 'Error: login cancelled' >&2; exit 1; }
printf 'Signed in as dev@example.com (Example Teams).\n'
"#;

fn sign_in_link() -> String {
    format!(
        "https://accounts.example.com/auth?challenge={}&state=end",
        "abcdefghij".repeat(35)
    )
}

fn agy_session() -> (tempfile::TempDir, TuiSession) {
    let bin = tempfile::tempdir().unwrap();
    let mock = std::env::var_os("MOCK_ACP_AGENT_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let test_binary = std::env::current_exe().unwrap();
            test_binary
                .ancestors()
                .nth(2)
                .unwrap()
                .join("mock_acp_agent")
        });
    let agy = bin.path().join("agy");
    std::fs::write(&agy, AGY).unwrap();
    std::fs::set_permissions(&agy, std::fs::Permissions::from_mode(0o755)).unwrap();
    let config = SessionConfig::new()
        .with_agent("gemini".into())
        .with_extra_path(bin.path().to_owned())
        .with_agent_env("MOCK_ACP_AGENT_BIN", mock.to_str().unwrap())
        .with_agent_env("SIGN_IN_LINK", sign_in_link())
        .with_mock_response("synthetic agy reply");
    let mut session = TuiSession::spawn_with_config(40, 120, config).unwrap();
    session
        .wait_for_text("Mock Default Model", TIMEOUT)
        .unwrap();
    (bin, session)
}

#[test]
fn login_takes_the_code_and_plan_then_returns_to_the_prompt() {
    let (_bin, mut session) = agy_session();

    session.submit_input("/login").unwrap();
    session
        .wait_for_text("Paste the authorization code", TIMEOUT)
        .unwrap();
    // The terminal must receive the link unbroken to open or copy it whole.
    let link = sign_in_link();
    session
        .wait_for(|screen| screen.contains("&state=end"), TIMEOUT)
        .unwrap();
    assert!(
        String::from_utf8_lossy(session.raw_output()).contains(&link),
        "the link was broken across lines"
    );
    session.send_str("\x1b[200~4/good\x1b[201~").unwrap();
    session.wait_for_text("4/good", TIMEOUT).unwrap();
    session.send_key(Key::Enter).unwrap();
    session.wait_for_text("Enter plan number", TIMEOUT).unwrap();
    session.send_key(Key::Char('1')).unwrap();
    session.send_key(Key::Enter).unwrap();
    session
        .wait_for_text("Signed in as dev@example.com (Example Teams).", TIMEOUT)
        .unwrap();

    session.submit_input("hello agy").unwrap();
    session
        .wait_for_text("synthetic agy reply", TIMEOUT)
        .unwrap();
}

#[test]
fn a_rejected_code_closes_the_panel_and_says_why() {
    let (_bin, mut session) = agy_session();

    session.submit_input("/login").unwrap();
    session
        .wait_for_text("Paste the authorization code", TIMEOUT)
        .unwrap();
    session.send_str("4/expired").unwrap();
    session.wait_for_text("4/expired", TIMEOUT).unwrap();
    session.send_key(Key::Enter).unwrap();
    session
        .wait_for_text("sign-in failed: token exchange failed", TIMEOUT)
        .unwrap();

    session.submit_input("hello agy").unwrap();
    session
        .wait_for_text("synthetic agy reply", TIMEOUT)
        .unwrap();
}

#[test]
fn escape_cancels_login_and_returns_to_the_prompt() {
    let (_bin, mut session) = agy_session();

    session.submit_input("/login").unwrap();
    session
        .wait_for_text("Paste the authorization code", TIMEOUT)
        .unwrap();
    session.send_key(Key::Escape).unwrap();
    session.wait_for_text("cancelled", TIMEOUT).unwrap();

    session.submit_input("hello agy").unwrap();
    session
        .wait_for_text("synthetic agy reply", TIMEOUT)
        .unwrap();
}
