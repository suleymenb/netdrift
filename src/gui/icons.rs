//! One icon set for the whole dashboard: Phosphor (regular), MIT licensed.

pub use egui_phosphor::regular as ph;

use super::model::StatusKey;
use super::state::View;
use crate::phase::Phase;

pub fn status(key: StatusKey) -> &'static str {
    match key {
        StatusKey::Ok => ph::CHECK_CIRCLE,
        StatusKey::Drift => ph::GIT_DIFF,
        StatusKey::Compliance => ph::SHIELD_WARNING,
        StatusKey::Error => ph::PLUGS,
        StatusKey::Pending => ph::CIRCLE_DASHED,
    }
}

pub fn view(view: View) -> &'static str {
    match view {
        View::Overview => ph::SQUARES_FOUR,
        View::Devices => ph::HARD_DRIVES,
        View::Compliance => ph::SHIELD_CHECK,
        View::History => ph::CLOCK_COUNTER_CLOCKWISE,
        View::Settings => ph::GEAR_SIX,
    }
}

pub fn phase(p: Phase) -> &'static str {
    match p {
        Phase::Queued => ph::HOURGLASS,
        Phase::Connecting => ph::PLUGS_CONNECTED,
        Phase::Authenticating => ph::KEY,
        Phase::Fetching => ph::DOWNLOAD_SIMPLE,
        Phase::Comparing => ph::ARROWS_LEFT_RIGHT,
        Phase::Done => ph::CHECK,
    }
}
