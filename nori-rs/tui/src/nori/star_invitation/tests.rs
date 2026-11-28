use super::*;
use pretty_assertions::assert_eq;

fn offered_launches(home: &std::path::Path, launches: i64) -> Vec<i64> {
    (1..=launches)
        .filter(|_| record_launch(home).expect("record launch"))
        .collect()
}

#[test]
fn the_invitation_returns_every_fifth_launch_until_dismissed() {
    let home = tempfile::tempdir().expect("temp home");

    assert_eq!(offered_launches(home.path(), 16), vec![5, 10, 15]);

    record_dismissal(home.path()).expect("dismiss");
    assert_eq!(offered_launches(home.path(), 10), Vec::<i64>::new());
}

#[test]
fn launches_and_dismissal_are_kept_in_notices_json() {
    let home = tempfile::tempdir().expect("temp home");
    offered_launches(home.path(), 5);
    record_dismissal(home.path()).expect("dismiss");

    let saved: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(home.path().join("notices.json")).expect("notices.json"),
    )
    .expect("json");

    assert_eq!(
        saved,
        serde_json::json!({ "launches": 5, "star_invitation_dismissed": true })
    );
}

#[test]
fn an_unreadable_file_offers_nothing_and_is_left_alone() {
    let home = tempfile::tempdir().expect("temp home");
    let path = home.path().join("notices.json");
    std::fs::write(&path, "not json").expect("write");

    assert!(record_launch(home.path()).is_err());
    assert!(record_dismissal(home.path()).is_err());
    assert_eq!(std::fs::read_to_string(&path).expect("read"), "not json");
}

#[test]
fn a_missing_home_folder_offers_nothing() {
    let home = tempfile::tempdir().expect("temp home");

    assert!(record_launch(&home.path().join("absent")).is_err());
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
fn without_a_signed_in_github_cli_tab_opens_the_repo() {
    assert_eq!(tab_action(star_invitation(false)), Some(OPEN_REPO_ACTION));
    assert_eq!(REPO_URL, "https://github.com/tilework-tech/nori-cli");
}

#[test]
fn with_a_signed_in_github_cli_tab_drafts_a_prompt_for_the_agent() {
    assert_eq!(
        tab_action(star_invitation(true)),
        Some(DRAFT_STAR_PROMPT_ACTION)
    );
    assert!(STAR_PROMPT.contains("gh api --method PUT /user/starred/tilework-tech/nori-cli"));
}

#[test]
fn both_variants_identify_as_the_star_invitation() {
    assert_eq!(star_invitation(false).id(), Some(STAR_NOTICE_ID));
    assert_eq!(star_invitation(true).id(), Some(STAR_NOTICE_ID));
}
