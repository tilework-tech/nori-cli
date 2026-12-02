//! Short tips about setting up skillsets and Nori's ACP client and
//! multi-session features.

use crate::history_cell::notice::Notice;

pub(crate) struct FeatureTip {
    pub(crate) id: &'static str,
    pub(crate) text: &'static str,
    /// Offered only while the nori-skillsets CLI is not on `PATH`. Launches
    /// that skip it leave it unseen.
    pub(crate) only_without_skillsets: bool,
}

/// Shown in this order, one per launch, each once.
pub(crate) const TIPS: &[FeatureTip] = &[
    FeatureTip {
        id: "skillsets",
        text: "Run npx nori-skillsets init to start managing your agent's skills and instructions as skillsets.",
        only_without_skillsets: true,
    },
    FeatureTip {
        id: "sessions",
        text: "Press Left on an empty prompt to see your agent sessions and move between them.",
        only_without_skillsets: false,
    },
    FeatureTip {
        id: "steer-queue",
        text: "While a turn runs, Enter steers your message into it and Tab queues it for the next turn.",
        only_without_skillsets: false,
    },
    FeatureTip {
        id: "agents",
        text: "/agent switches to another ACP agent, such as Claude Code, Codex, or Gemini.",
        only_without_skillsets: false,
    },
    FeatureTip {
        id: "transcript",
        text: "Ctrl+T opens the full transcript, and /screen switches to a full-screen view.",
        only_without_skillsets: false,
    },
    FeatureTip {
        id: "host",
        text: "Run nori host, then nori attach from any terminal: sessions keep running after a terminal closes.",
        only_without_skillsets: false,
    },
    FeatureTip {
        id: "settings",
        text: "/settings changes hotkeys, vim mode, footer segments, notifications, and more.",
        only_without_skillsets: false,
    },
];

pub(crate) fn notice(tip: &FeatureTip) -> Notice {
    Notice::new("nori", "tip", tip.text)
}
