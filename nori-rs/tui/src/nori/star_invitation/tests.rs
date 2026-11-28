use super::*;
use pretty_assertions::assert_eq;

#[test]
fn the_invitation_is_offered_once_on_the_fifth_launch() {
    let home = tempfile::tempdir().expect("temp home");

    let offers: Vec<bool> = (1..=8)
        .map(|_| record_launch(home.path()).expect("record launch"))
        .collect();

    assert_eq!(
        offers,
        vec![false, false, false, false, true, false, false, false]
    );
}

#[test]
fn launches_are_kept_in_notices_json() {
    let home = tempfile::tempdir().expect("temp home");
    for _ in 0..5 {
        record_launch(home.path()).expect("record launch");
    }

    let saved: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(home.path().join("notices.json")).expect("notices.json"),
    )
    .expect("json");

    assert_eq!(
        saved,
        serde_json::json!({ "launches": 5, "star_invitation_offered": true })
    );
}

#[test]
fn an_unreadable_file_offers_nothing_and_is_left_alone() {
    let home = tempfile::tempdir().expect("temp home");
    let path = home.path().join("notices.json");
    std::fs::write(&path, "not json").expect("write");

    assert!(record_launch(home.path()).is_err());
    assert_eq!(std::fs::read_to_string(&path).expect("read"), "not json");
}

#[test]
fn a_missing_home_folder_offers_nothing() {
    let home = tempfile::tempdir().expect("temp home");

    assert!(record_launch(&home.path().join("absent")).is_err());
}

#[test]
fn the_invitation_offers_to_open_the_public_repo() {
    let mut slot = crate::history_cell::notice::NoticeSlot::default();
    slot.offer(star_invitation());

    let key = crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Tab,
        crossterm::event::KeyModifiers::NONE,
    );
    let prompt = crate::history_cell::notice::PromptState {
        is_empty: true,
        is_busy: false,
    };
    let crate::history_cell::notice::NoticeKey::Settled { invoked, .. } =
        slot.handle_key(key, prompt)
    else {
        panic!("Tab should run the action");
    };

    assert_eq!(invoked, Some(OPEN_REPO_ACTION));
    assert_eq!(REPO_URL, "https://github.com/tilework-tech/nori-cli");
}
