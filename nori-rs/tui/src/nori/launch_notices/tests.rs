use super::*;
use pretty_assertions::assert_eq;

/// What each launch offers on an install with skillsets set up: "star",
/// "tip <id>", or nothing.
fn offers(home: &std::path::Path, launches: i64) -> Vec<String> {
    offers_with(home, launches, true)
}

fn offers_with(home: &std::path::Path, launches: i64, skillsets_installed: bool) -> Vec<String> {
    (0..launches)
        .map(|_| {
            let offers = record_launch(home, || skillsets_installed).expect("record launch");
            let mut parts = Vec::new();
            if offers.star_invitation {
                parts.push("star".to_string());
            }
            if let Some(tip) = offers.tip {
                let tip = tips::TIPS
                    .iter()
                    .find(|known| tips::notice(known) == tip)
                    .expect("a known tip");
                parts.push(format!("tip {}", tip.id));
            }
            parts.join(" + ")
        })
        .collect()
}

#[test]
fn tips_land_on_even_launches_and_the_star_on_every_fifth() {
    let home = tempfile::tempdir().expect("temp home");

    assert_eq!(
        offers(home.path(), 16),
        vec![
            "",
            "tip sessions",
            "",
            "tip steer-queue",
            "star",
            "tip agents",
            "",
            "tip transcript",
            "",
            "star",
            "",
            "tip host",
            "",
            "tip settings",
            "star",
            "",
        ]
    );
}

#[test]
fn without_skillsets_the_init_tip_comes_first() {
    let home = tempfile::tempdir().expect("temp home");

    assert_eq!(
        offers_with(home.path(), 8, false),
        vec![
            "",
            "tip skillsets",
            "",
            "tip sessions",
            "star",
            "tip steer-queue",
            "",
            "tip agents",
        ]
    );
}

#[test]
fn the_init_tip_names_the_current_command() {
    let home = tempfile::tempdir().expect("temp home");
    offers_with(home.path(), 1, false);

    let tip = record_launch(home.path(), || false)
        .expect("record launch")
        .tip
        .expect("a tip on the second launch");

    assert_eq!(
        tip,
        crate::history_cell::notice::Notice::new(
            "nori",
            "tip",
            "Run npx nori-skillsets init to start managing your agent's skills and instructions as skillsets.",
        )
    );
}

#[test]
fn launches_with_skillsets_set_up_leave_the_init_tip_unseen() {
    let home = tempfile::tempdir().expect("temp home");
    offers_with(home.path(), 2, true);

    assert_eq!(
        offers_with(home.path(), 2, false),
        vec!["", "tip skillsets"]
    );
}

#[test]
fn a_dismissed_invitation_never_returns() {
    let home = tempfile::tempdir().expect("temp home");
    offers(home.path(), 5);

    record_dismissal(home.path()).expect("dismiss");

    assert!(offers(home.path(), 20).iter().all(|offer| offer != "star"));
}

#[test]
fn launches_dismissal_and_tips_are_kept_in_notices_json() {
    let home = tempfile::tempdir().expect("temp home");
    offers(home.path(), 5);
    record_dismissal(home.path()).expect("dismiss");

    let saved: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(home.path().join("notices.json")).expect("notices.json"),
    )
    .expect("json");

    assert_eq!(
        saved,
        serde_json::json!({
            "launches": 5,
            "star_invitation_dismissed": true,
            "tips_shown": ["sessions", "steer-queue"],
        })
    );
}

#[test]
fn a_file_from_before_tips_keeps_its_count() {
    let home = tempfile::tempdir().expect("temp home");
    std::fs::write(
        home.path().join("notices.json"),
        r#"{"launches":5,"star_invitation_dismissed":true}"#,
    )
    .expect("write");

    assert_eq!(offers(home.path(), 1), vec!["tip sessions"]);
}

#[test]
fn an_unreadable_file_offers_nothing_and_is_left_alone() {
    let home = tempfile::tempdir().expect("temp home");
    let path = home.path().join("notices.json");
    std::fs::write(&path, "not json").expect("write");

    assert!(record_launch(home.path(), || true).is_err());
    assert!(record_dismissal(home.path()).is_err());
    assert_eq!(std::fs::read_to_string(&path).expect("read"), "not json");
}

#[test]
fn a_missing_home_folder_offers_nothing() {
    let home = tempfile::tempdir().expect("temp home");

    assert!(record_launch(&home.path().join("absent"), || true).is_err());
}

fn tab_action(notice: crate::history_cell::notice::Notice) -> Option<&'static str> {
    let mut slot = crate::history_cell::notice::NoticeSlot::default();
    slot.offer(notice);
    let key = crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Tab,
        crossterm::event::KeyModifiers::NONE,
    );
    let prompt = crate::history_cell::notice::PromptState {
        is_empty: true,
        is_busy: false,
    };
    match slot.handle_key(key, prompt) {
        crate::history_cell::notice::NoticeKey::Settled { invoked, .. } => invoked,
        crate::history_cell::notice::NoticeKey::PassThrough => None,
    }
}

#[test]
fn tips_are_plain_notes_without_actions() {
    for tip in tips::TIPS {
        assert_eq!(tab_action(tips::notice(tip)), None, "{}", tip.id);
    }
}

#[test]
fn without_a_signed_in_github_cli_tab_opens_the_repo() {
    assert_eq!(
        tab_action(star::star_invitation(false)),
        Some(star::OPEN_REPO_ACTION)
    );
    assert_eq!(star::REPO_URL, "https://github.com/tilework-tech/nori-cli");
}

#[test]
fn with_a_signed_in_github_cli_tab_drafts_a_prompt_for_the_agent() {
    assert_eq!(
        tab_action(star::star_invitation(true)),
        Some(star::DRAFT_STAR_PROMPT_ACTION)
    );
    assert!(star::STAR_PROMPT.contains("gh api --method PUT /user/starred/tilework-tech/nori-cli"));
}

#[test]
fn both_variants_identify_as_the_star_invitation() {
    assert_eq!(
        star::star_invitation(false).id(),
        Some(star::STAR_NOTICE_ID)
    );
    assert_eq!(star::star_invitation(true).id(), Some(star::STAR_NOTICE_ID));
}
