use super::*;
use crossterm::event::KeyModifiers;
use pretty_assertions::assert_eq;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::mpsc::unbounded_channel;

fn listing(
    origin: AgentOrigin,
    slug: &str,
    name: &str,
    status: &'static str,
    description: &str,
) -> AgentListing {
    let shown = origin != AgentOrigin::Registry;
    AgentListing {
        slug: slug.into(),
        name: name.into(),
        description: description.into(),
        origin,
        version: (origin == AgentOrigin::Registry).then(|| "1.4.0".into()),
        status,
        shown,
        shown_by_default: shown,
    }
}

fn listings() -> Vec<AgentListing> {
    use AgentOrigin::Custom;
    use AgentOrigin::Nori;
    use AgentOrigin::Registry;
    vec![
        listing(Nori, "claude-code", "Claude Code", "npm", "Anthropic"),
        listing(Nori, "goose", "goose", "installed", "A local AI agent"),
        listing(Custom, "lab", "Lab Agent", "installed", ""),
        listing(Registry, "birch", "Birch", "download", "Plans in branches"),
        listing(
            Registry,
            "red-cedar",
            "Red Cedar",
            "npm",
            "Works through long tasks with a rather long description",
        ),
        listing(Registry, "willow", "Willow", "not available", "Bends"),
    ]
}

struct Fixture {
    view: RegistryPickerView,
    events: UnboundedReceiver<AppEvent>,
}

fn open(opened_from: OpenedFrom) -> Fixture {
    let (tx, events) = unbounded_channel();
    Fixture {
        view: RegistryPickerView::new(
            listings(),
            Freshness::Checking,
            opened_from,
            AppEventSender::new(tx),
        ),
        events,
    }
}

impl Fixture {
    fn press(&mut self, code: KeyCode) {
        self.view
            .handle_key_event(KeyEvent::new(code, KeyModifiers::NONE));
    }

    fn search(&mut self, text: &str) {
        self.press(KeyCode::Char('/'));
        for character in text.chars() {
            self.press(KeyCode::Char(character));
        }
    }

    fn saved_listings(&mut self) -> Vec<String> {
        match self.events.try_recv() {
            Ok(AppEvent::SaveAgentPicker { listings, .. }) => {
                listings.into_iter().map(|listing| listing.slug).collect()
            }
            other => panic!("nothing was saved: {other:?}"),
        }
    }

    /// What Enter saved: the checked agents, sorted.
    fn saved(&mut self) -> Vec<String> {
        match self.events.try_recv() {
            Ok(AppEvent::SaveAgentPicker { mut checked, .. }) => {
                checked.sort();
                checked
            }
            other => panic!("nothing was saved: {other:?}"),
        }
    }

    fn screen(&self, width: u16) -> String {
        let area = Rect::new(0, 0, width, self.view.desired_height(width));
        let mut buffer = Buffer::empty(area);
        self.view.render(area, &mut buffer);
        (0..area.height)
            .map(|y| {
                (0..area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
                    .trim_end()
                    .to_owned()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[test]
fn the_checklist_shows_every_agent_by_where_it_comes_from() {
    insta::assert_snapshot!("registry_checklist", open(OpenedFrom::Command).screen(110));
}

#[test]
fn a_narrow_terminal_keeps_the_name_and_status() {
    insta::assert_snapshot!(
        "registry_checklist_narrow",
        open(OpenedFrom::Command).screen(50)
    );
}

#[test]
fn space_checks_the_searched_agent_and_enter_saves_the_whole_list() {
    let mut fixture = open(OpenedFrom::Command);
    fixture.search("redcedar");
    insta::assert_snapshot!("registry_checklist_search", fixture.screen(110));

    fixture.press(KeyCode::Char(' '));
    fixture.press(KeyCode::Enter);

    assert_eq!(
        fixture.saved(),
        ["claude-code", "goose", "lab", "red-cedar"]
    );
    assert!(fixture.view.is_complete());
}

#[test]
fn space_unchecks_an_agent_that_is_listed() {
    let mut fixture = open(OpenedFrom::Command);

    fixture.press(KeyCode::Char(' '));
    fixture.press(KeyCode::Enter);

    assert_eq!(fixture.saved(), ["goose", "lab"]);
}

#[test]
fn escape_ends_a_search_first_and_then_leaves_without_saving() {
    let mut fixture = open(OpenedFrom::Command);
    fixture.search("willow");
    fixture.press(KeyCode::Char(' '));

    fixture.press(KeyCode::Esc);
    assert!(!fixture.view.is_complete());
    fixture.press(KeyCode::Esc);

    assert!(fixture.view.is_complete());
    assert!(fixture.events.try_recv().is_err());
}

#[test]
fn cancelling_a_checklist_opened_from_the_agent_picker_returns_there() {
    let mut fixture = open(OpenedFrom::AgentPicker);

    fixture.press(KeyCode::Esc);

    assert!(matches!(
        fixture.events.try_recv(),
        Ok(AppEvent::ReturnToAgentPicker)
    ));
}

#[test]
fn a_registry_that_arrives_late_keeps_what_was_checked_meanwhile() {
    let mut fixture = open(OpenedFrom::Command);
    fixture.press(KeyCode::Char(' ')); // Claude Code off
    fixture.search("birch");
    fixture.press(KeyCode::Char(' '));
    fixture.press(KeyCode::Esc);
    let mut newer = listings();
    newer.push(listing(
        AgentOrigin::Registry,
        "yew",
        "Yew",
        "npm",
        "New today",
    ));

    fixture
        .view
        .update_agent_registry(&newer, Freshness::Current);

    let screen = fixture.screen(110);
    assert!(
        screen.contains("Yew") && screen.contains("up to date"),
        "{screen}"
    );
    fixture.press(KeyCode::Enter);
    assert_eq!(fixture.saved(), ["birch", "goose", "lab"]);
}

/// An agent that arrived after the last redraw was never offered, so saving
/// must not count it as unchecked.
#[test]
fn saving_names_the_agents_that_were_on_screen() {
    let mut fixture = open(OpenedFrom::Command);

    fixture.press(KeyCode::Enter);

    let on_screen: Vec<String> = listings().into_iter().map(|listing| listing.slug).collect();
    assert_eq!(fixture.saved_listings(), on_screen);
}
