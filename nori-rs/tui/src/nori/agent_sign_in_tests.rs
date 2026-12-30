use super::*;
use crate::test_backend::VT100Backend;
use pretty_assertions::assert_eq;
use ratatui::Terminal;
use std::path::Path;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;

const LINK: &str = "https://accounts.google.com/o/oauth2/auth?client_id=example&code_challenge=example&redirect_uri=https%3A%2F%2Fantigravity.google%2Foauth-callback&state=example";

/// Prints and reads what `agy login --no-browser` 1.6.6 does over pipes: the
/// link, a code prompt, a plan prompt with no trailing newline, the result.
/// A code other than `4/good` fails the way a rejected code does.
const AGY_LOGIN: &str = r#"
printf 'Open this URL in a browser to sign in with Google:\n\n  %s\n\n' "$LINK"
printf 'Paste the authorization code (or full callback URL) and press Enter:\n'
read -r code || exit 1
if [ "$code" != "4/good" ]; then
  echo 'E1230 20:32:02.761540       1 unified_oauth.go:278] token exchange failed' >&2
  echo 'Error: token exchange failed: oauth2: "invalid_grant" "Bad Request"' >&2
  exit 1
fi
printf 'Select a plan for dev@example.com:\n  1. Example Personal\n  2. Example Teams\n'
printf 'Enter plan number (1-2, or q to cancel): '
read -r plan || exit 1
[ "$plan" = 2 ] || { echo 'Error: login cancelled: no plan selected' >&2; exit 1; }
printf 'Signed in as dev@example.com (Example Teams).\n'
"#;

struct SignIn {
    view: AgentSignInView,
    rx: UnboundedReceiver<AppEvent>,
    /// Everything printed to the transcript so far.
    transcript: String,
    outcome: Option<SignInOutcome>,
    dir: tempfile::TempDir,
}

impl SignIn {
    fn start(script: &str) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("agy-login.sh");
        std::fs::write(&path, script).expect("write stand-in");
        let mut command = tokio::process::Command::new("sh");
        command
            .arg(path)
            .env("LINK", LINK)
            .env("PID_FILE", dir.path().join("pid"));
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let view = AgentSignInView::start(
            command,
            "Antigravity".to_string(),
            AppEventSender::new(tx),
            FrameRequester::test_dummy(),
        )
        .expect("stand-in starts");
        Self {
            view,
            rx,
            transcript: String::new(),
            outcome: None,
            dir,
        }
    }

    fn drain(&mut self) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                AppEvent::InsertHistoryCell(cell) => {
                    for line in cell.display_lines(80) {
                        self.transcript.push_str(&line.to_string());
                        self.transcript.push('\n');
                    }
                }
                AppEvent::AgentSignInEnded { outcome, .. } => self.outcome = Some(outcome),
                _ => {}
            }
        }
    }

    async fn wait_for(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        for _ in 0..1000 {
            self.drain();
            if done(self) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("timed out waiting for {what}; panel:\n{}", self.panel());
    }

    async fn wait_for_panel(&mut self, text: &str) {
        self.wait_for(text, |sign_in| sign_in.panel().contains(text))
            .await;
    }

    async fn wait_for_outcome(&mut self) -> SignInOutcome {
        self.wait_for("the outcome", |sign_in| sign_in.outcome.is_some())
            .await;
        self.outcome.clone().expect("outcome")
    }

    fn panel(&self) -> String {
        self.panel_in(self.view.desired_height(72))
    }

    fn panel_in(&self, height: u16) -> String {
        let mut terminal = Terminal::new(VT100Backend::new(72, height)).expect("terminal");
        terminal
            .draw(|frame| self.view.render(frame.area(), frame.buffer_mut()))
            .expect("render");
        terminal.backend().to_string()
    }

    fn enter(&mut self, text: &str) {
        for c in text.chars() {
            self.press(KeyCode::Char(c));
        }
        self.press(KeyCode::Enter);
    }

    fn press(&mut self, code: KeyCode) {
        self.view
            .handle_key_event(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

fn is_running(pid_file: &Path) -> bool {
    let pid = std::fs::read_to_string(pid_file).expect("pid file");
    std::process::Command::new("kill")
        .args(["-0", pid.trim()])
        .stderr(std::process::Stdio::null())
        .status()
        .expect("kill -0")
        .success()
}

#[tokio::test]
async fn pasted_code_and_chosen_plan_sign_in() {
    let mut sign_in = SignIn::start(AGY_LOGIN);

    sign_in.wait_for_panel("Paste the authorization code").await;
    sign_in
        .wait_for("the link", |sign_in| sign_in.transcript.contains(LINK))
        .await;
    insta::assert_snapshot!("asks_for_the_code", sign_in.panel());
    // Terminals only recognize a wrapped link that shares its line with nothing.
    assert!(
        sign_in.transcript.lines().any(|line| line == LINK),
        "{}",
        sign_in.transcript
    );

    // A paste often carries the newline that ended the copied line.
    sign_in.view.handle_paste("4/good\n".to_string());
    sign_in.press(KeyCode::Enter);
    sign_in.wait_for_panel("Enter plan number").await;
    insta::assert_snapshot!("asks_for_the_plan", sign_in.panel());

    sign_in.enter("2");
    assert_eq!(
        sign_in.wait_for_outcome().await,
        SignInOutcome::Finished("Signed in as dev@example.com (Example Teams).".to_string())
    );
    assert!(sign_in.view.is_complete());
}

#[tokio::test]
async fn a_rejected_code_reports_the_reason_without_the_log_line() {
    let mut sign_in = SignIn::start(AGY_LOGIN);
    sign_in.wait_for_panel("Paste the authorization code").await;

    // Nothing to send yet, so the question stays.
    sign_in.enter("  ");
    assert!(sign_in.panel().contains("Paste the authorization code"));
    sign_in.enter("4/expired");

    assert_eq!(
        sign_in.wait_for_outcome().await,
        SignInOutcome::Failed(
            r#"token exchange failed: oauth2: "invalid_grant" "Bad Request""#.to_string()
        )
    );
}

#[tokio::test]
async fn an_exit_without_any_message_still_says_it_failed() {
    let mut sign_in = SignIn::start("exit 3");

    let SignInOutcome::Failed(reason) = sign_in.wait_for_outcome().await else {
        panic!("expected a failure, got {:?}", sign_in.outcome);
    };
    assert!(reason.contains('3'), "{reason}");
}

/// With a Gemini API key in use, agy exits at once and asks for nothing.
#[tokio::test]
async fn an_agent_that_needs_no_sign_in_reports_its_own_words() {
    let words = "Using Gemini API key (GEMINI_API_KEY); Google OAuth login is not needed.";
    let mut sign_in = SignIn::start(&format!("echo '{words}'"));

    assert_eq!(
        sign_in.wait_for_outcome().await,
        SignInOutcome::Finished(words.to_string())
    );
}

#[tokio::test]
async fn closing_the_panel_stops_the_sign_in() {
    let mut sign_in = SignIn::start(&format!("echo $$ > \"$PID_FILE\"\n{AGY_LOGIN}"));
    sign_in.wait_for_panel("Paste the authorization code").await;
    let pid_file = sign_in.dir.path().join("pid");
    assert!(is_running(&pid_file));

    sign_in.view.on_escape();

    assert!(sign_in.view.is_complete());
    assert_eq!(sign_in.wait_for_outcome().await, SignInOutcome::Cancelled);
    sign_in
        .wait_for("agy to stop", |_| !is_running(&pid_file))
        .await;
}

#[tokio::test]
async fn a_pasted_callback_url_wider_than_the_panel_shows_its_end() {
    let mut sign_in = SignIn::start(AGY_LOGIN);
    sign_in.wait_for_panel("Paste the authorization code").await;

    sign_in.view.handle_paste(format!(
        "https://antigravity.google/oauth-callback?state={}&code=THE-END",
        "x".repeat(120)
    ));

    insta::assert_snapshot!("shows_the_end_of_a_long_entry", sign_in.panel());
}

#[tokio::test]
async fn a_short_terminal_still_shows_where_to_type() {
    let mut sign_in = SignIn::start(AGY_LOGIN);
    sign_in.wait_for_panel("Paste the authorization code").await;

    sign_in.view.handle_paste("4/good".to_string());

    insta::assert_snapshot!("fits_a_short_terminal", sign_in.panel_in(7));
}

#[tokio::test]
async fn a_second_link_reaches_the_transcript_too() {
    let mut sign_in = SignIn::start(
        "echo https://example.com/sign-in; echo 'Code:'; read -r code; echo https://example.com/confirm; read -r done",
    );
    sign_in.wait_for_panel("Code:").await;

    sign_in.enter("y");

    sign_in
        .wait_for("the second link", |sign_in| {
            sign_in.transcript.contains("https://example.com/confirm")
        })
        .await;
}

/// The command closed its output but did not exit.
#[tokio::test]
async fn closing_the_panel_stops_a_command_that_went_quiet() {
    let mut sign_in = SignIn::start("echo $$ > \"$PID_FILE\"; exec >&- 2>&-; sleep 600");
    let pid_file = sign_in.dir.path().join("pid");
    sign_in
        .wait_for("the command to start", |_| {
            std::fs::read_to_string(&pid_file).is_ok_and(|pid| !pid.trim().is_empty())
        })
        .await;
    tokio::time::sleep(Duration::from_millis(100)).await;

    sign_in.view.on_escape();

    assert_eq!(sign_in.wait_for_outcome().await, SignInOutcome::Cancelled);
    sign_in
        .wait_for("the command to stop", |_| !is_running(&pid_file))
        .await;
}
