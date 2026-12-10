//! Live progress of one device while a check runs (used by the dashboard).
//!
//! The CLI does not listen to phases; reporting one is a no-op unless a hook
//! was installed, so the check itself behaves exactly the same either way.

use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// Where a device is in the pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Queued,
    Connecting,
    Authenticating,
    Fetching,
    Comparing,
    Done,
}

impl Phase {
    pub const ALL: [Phase; 6] = [
        Phase::Queued,
        Phase::Connecting,
        Phase::Authenticating,
        Phase::Fetching,
        Phase::Comparing,
        Phase::Done,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Phase::Queued => "queued",
            Phase::Connecting => "connecting",
            Phase::Authenticating => "authenticating",
            Phase::Fetching => "fetching",
            Phase::Comparing => "comparing",
            Phase::Done => "done",
        }
    }
}

/// Optional callback for one device's phase changes.
#[derive(Clone, Default)]
pub struct PhaseHook(Option<Arc<dyn Fn(Phase) + Send + Sync>>);

impl PhaseHook {
    pub fn new(f: impl Fn(Phase) + Send + Sync + 'static) -> Self {
        Self(Some(Arc::new(f)))
    }

    pub fn report(&self, phase: Phase) {
        if let Some(f) = &self.0 {
            f(phase);
        }
    }
}

impl fmt::Debug for PhaseHook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.0.is_some() {
            "PhaseHook(set)"
        } else {
            "PhaseHook(none)"
        })
    }
}

/// Phase callback for a whole run: (device name, phase).
pub type PhaseFn = Arc<dyn Fn(&str, Phase) + Send + Sync>;

/// The per-device hook for `device` from a run-wide callback.
pub fn hook_for(phases: &Option<PhaseFn>, device: &str) -> PhaseHook {
    match phases {
        Some(f) => {
            let f = f.clone();
            let name = device.to_string();
            PhaseHook::new(move |p| f(&name, p))
        }
        None => PhaseHook::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn hooks_forward_device_and_phase() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        let phases: Option<PhaseFn> = Some(Arc::new(move |d: &str, p: Phase| {
            sink.lock().unwrap().push((d.to_string(), p));
        }));
        hook_for(&phases, "r1").report(Phase::Fetching);
        hook_for(&None, "r2").report(Phase::Done); // no-op
        assert_eq!(
            *seen.lock().unwrap(),
            vec![("r1".to_string(), Phase::Fetching)]
        );
        assert!(Phase::Queued < Phase::Done);
    }
}
