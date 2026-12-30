//! `/registry`: the checklist of agents that `/agent` lists.
//!
//! Every known agent has one row. Space checks or unchecks it, Enter saves the
//! whole list, and Esc leaves it as it was. Nothing here starts or downloads an
//! agent.

use std::collections::BTreeSet;

use crossterm::event::KeyCode;
use crossterm::event::KeyEvent;
use crossterm::event::KeyEventKind;
use nori_harness::agent_picker::AgentListing;
use nori_harness::agent_picker::AgentOrigin;
use nori_tui_components::KeyHint;
use nori_tui_components::Picker;
use nori_tui_components::PickerAction;
use nori_tui_components::PickerColumn;
use nori_tui_components::PickerColumnWidth;
use nori_tui_components::PickerDensity;
use nori_tui_components::PickerItem;
use nori_tui_components::PickerMode;
use nori_tui_components::PickerOutcome;
use nori_tui_components::PickerState;
use nori_tui_components::SearchMode;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::widgets::Widget;

use crate::app_event::AppEvent;
use crate::app_event_sender::AppEventSender;
use crate::bottom_pane::BottomPaneView;
use crate::bottom_pane::CancellationEvent;
use crate::bottom_pane::picker_keys;
use crate::render::renderable::Renderable;

const NAME: &str = "name";
const STATUS: &str = "status";
const VERSION: &str = "version";
const DESCRIPTION: &str = "description";
/// Rows of agents and headings shown at once.
const VISIBLE_ROWS: usize = 12;

/// Where the checklist was opened, and so where leaving it returns to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OpenedFrom {
    Command,
    AgentPicker,
}

/// How the list on screen relates to the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Freshness {
    Checking,
    Current,
    /// The registry did not answer; the list is from `saved`, a date, or only
    /// has the agents Nori ships with.
    Offline {
        saved: Option<String>,
    },
}

pub(crate) struct RegistryPickerView {
    /// The agents behind the rows.
    listings: Vec<AgentListing>,
    state: PickerState<String>,
    freshness: Freshness,
    opened_from: OpenedFrom,
    app_event_tx: AppEventSender,
    complete: bool,
}

impl RegistryPickerView {
    pub(crate) fn new(
        listings: Vec<AgentListing>,
        freshness: Freshness,
        opened_from: OpenedFrom,
        app_event_tx: AppEventSender,
    ) -> Self {
        let columns = [
            PickerColumn::flexible(NAME, "Agent").width(PickerColumnWidth::Flexible {
                min: 16,
                max: 24,
                weight: 1,
            }),
            PickerColumn::fixed(STATUS, "Status", 13),
            PickerColumn::fixed(VERSION, "Version", 12).hide_below(80),
            PickerColumn::flexible(DESCRIPTION, "Description")
                .width(PickerColumnWidth::Flexible {
                    min: 12,
                    max: 80,
                    weight: 3,
                })
                .hide_below(56),
        ];
        let mut state = PickerState::new("Agents in /agent", columns, items(&listings))
            .mode(PickerMode::Multi)
            // Names have spaces, and Space checks a row, so a search must match
            // without them.
            .search_mode(SearchMode::Fuzzy)
            .search_placeholder("Name or ID")
            .page_size(VISIBLE_ROWS);
        state.selected_keys = listings
            .iter()
            .filter(|listing| listing.shown)
            .map(|listing| listing.slug.clone())
            .collect();
        let mut view = Self {
            listings,
            state,
            freshness,
            opened_from,
            app_event_tx,
            complete: false,
        };
        view.describe();
        view
    }

    fn describe(&mut self) {
        let checked = self.state.selected_keys.len();
        let freshness = match &self.freshness {
            Freshness::Checking => "checking the registry…".to_owned(),
            Freshness::Current => "registry is up to date".to_owned(),
            Freshness::Offline { saved: Some(date) } => {
                format!("registry unreachable, list from {date}")
            }
            Freshness::Offline { saved: None } => {
                "registry unreachable, showing the agents Nori ships with".to_owned()
            }
        };
        self.state.subtitle = Some(format!(
            "{checked} checked · {freshness} · an agent downloads on its first start"
        ));
    }

    fn apply(&mut self, action: PickerAction) {
        match self.state.handle(action) {
            PickerOutcome::Submitted(checked) => {
                self.app_event_tx.send(AppEvent::SaveAgentPicker {
                    listings: std::mem::take(&mut self.listings),
                    checked,
                    opened_from: self.opened_from,
                });
                self.complete = true;
            }
            PickerOutcome::Toggled { .. } => self.describe(),
            PickerOutcome::Cancelled => {
                if self.opened_from == OpenedFrom::AgentPicker {
                    self.app_event_tx.send(AppEvent::ReturnToAgentPicker);
                }
                self.complete = true;
            }
            PickerOutcome::Unchanged
            | PickerOutcome::SelectionChanged(_)
            | PickerOutcome::Selected(_)
            | PickerOutcome::SearchModeChanged(_)
            | PickerOutcome::QueryChanged(_)
            | PickerOutcome::CategoryChanged(_) => {}
        }
    }
}

fn items(listings: &[AgentListing]) -> Vec<PickerItem<String>> {
    let mut items = Vec::new();
    let mut previous = None;
    for listing in listings {
        if previous != Some(listing.origin) {
            previous = Some(listing.origin);
            let heading = match listing.origin {
                AgentOrigin::Nori => "Included with Nori",
                AgentOrigin::Custom => "From your config.toml",
                AgentOrigin::Registry => "ACP registry",
            };
            // A space cannot be in an agent ID.
            items.push(
                PickerItem::new(format!("heading {heading}"), NAME, heading)
                    .search_text("")
                    .section_heading(true),
            );
        }
        items.push(
            PickerItem::new(listing.slug.clone(), NAME, listing.name.clone())
                .cell(STATUS, listing.status)
                .cell(VERSION, listing.version.clone().unwrap_or_default())
                .cell(DESCRIPTION, listing.description.clone())
                .search_text(format!("{} {}", listing.name, listing.slug)),
        );
    }
    items
}

impl BottomPaneView for RegistryPickerView {
    fn handle_key_event(&mut self, key: KeyEvent) {
        if key.kind == KeyEventKind::Release {
            return;
        }
        let action = match key.code {
            KeyCode::Char(' ') if key.modifiers.is_empty() => PickerAction::Toggle,
            KeyCode::Esc if !self.state.search_active => PickerAction::Cancel,
            _ => match picker_keys::navigation_action(&key, self.state.search_active) {
                Some(action) => action,
                None => return,
            },
        };
        self.apply(action);
    }

    fn is_complete(&self) -> bool {
        self.complete
    }

    fn on_ctrl_c(&mut self) -> CancellationEvent {
        self.apply(PickerAction::Cancel);
        CancellationEvent::Handled
    }

    fn on_escape(&mut self) -> CancellationEvent {
        self.apply(if self.state.search_active {
            PickerAction::DeactivateSearch
        } else {
            PickerAction::Cancel
        });
        CancellationEvent::Handled
    }

    fn handle_paste(&mut self, pasted: String) -> bool {
        if self.state.search_active {
            for character in pasted.chars().filter(|c| !c.is_control() && *c != ' ') {
                self.apply(PickerAction::AppendQuery(character));
            }
        }
        true
    }

    /// Show a newer registry without losing what the user has checked.
    fn update_agent_registry(&mut self, listings: &[AgentListing], freshness: Freshness) -> bool {
        let known: BTreeSet<&str> = self
            .state
            .items
            .iter()
            .map(|item| item.key.as_str())
            .collect();
        let mut checked: Vec<String> = listings
            .iter()
            .filter(|listing| listing.shown && !known.contains(listing.slug.as_str()))
            .map(|listing| listing.slug.clone())
            .collect();
        self.state
            .selected_keys
            .retain(|key| listings.iter().any(|listing| listing.slug == *key));
        self.state.selected_keys.append(&mut checked);
        self.state.replace_items(items(listings));
        self.listings = listings.to_vec();
        self.freshness = freshness;
        self.describe();
        true
    }
}

impl Renderable for RegistryPickerView {
    fn render(&self, area: Rect, buf: &mut Buffer) {
        Picker::new(&self.state)
            .theme(crate::style::component_theme())
            .density(PickerDensity::Compact)
            .show_details(false)
            .footer_hints(if self.state.search_active {
                vec![
                    KeyHint::new("↑↓", "move"),
                    KeyHint::new("space", "check"),
                    KeyHint::new("enter", "save"),
                    KeyHint::new("esc", "end search"),
                ]
            } else {
                vec![
                    KeyHint::new("↑↓/j/k", "move"),
                    KeyHint::new("space", "check"),
                    KeyHint::new("/", "search"),
                    KeyHint::new("enter", "save"),
                    KeyHint::new("esc", "cancel"),
                ]
            })
            .render(area, buf);
    }

    fn desired_height(&self, _width: u16) -> u16 {
        // Title, subtitle, search, column header, footer and spacing.
        const CHROME: usize = 8;
        (self.state.visible_indices().len().clamp(3, VISIBLE_ROWS) + CHROME) as u16
    }
}

#[cfg(test)]
#[path = "registry_picker_tests.rs"]
mod tests;
