//! Short tips about Nori's ACP client and multi-session features.

use crate::history_cell::notice::Notice;

pub(crate) struct FeatureTip {
    pub(crate) id: &'static str,
    pub(crate) text: &'static str,
}

/// Shown in this order, one per launch, each once.
pub(crate) const TIPS: &[FeatureTip] = &[
    FeatureTip {
        id: "sessions",
        text: "Press Left on an empty prompt to see your agent sessions and move between them.",
    },
    FeatureTip {
        id: "steer-queue",
        text: "While a turn runs, Enter steers your message into it and Tab queues it for the next turn.",
    },
    FeatureTip {
        id: "agents",
        text: "/agent switches to another ACP agent, such as Claude Code, Codex, or Gemini.",
    },
    FeatureTip {
        id: "transcript",
        text: "Ctrl+T opens the full transcript, and /screen switches to a full-screen view.",
    },
    FeatureTip {
        id: "host",
        text: "Run nori host, then nori attach from any terminal: sessions keep running after a terminal closes.",
    },
    FeatureTip {
        id: "settings",
        text: "/settings changes hotkeys, vim mode, footer segments, notifications, and more.",
    },
];

pub(crate) fn notice(tip: &FeatureTip) -> Notice {
    Notice::new("nori", "tip", tip.text)
}
