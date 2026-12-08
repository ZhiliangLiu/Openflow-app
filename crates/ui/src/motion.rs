use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotionDuration {
    Fast,
    Normal,
    Emphasis,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MotionPolicy {
    pub reduced_motion: bool,
}

impl MotionPolicy {
    pub fn from_app(cx: &gpui_kit::App) -> Self {
        Self {
            reduced_motion: cx.reduce_motion(),
        }
    }

    pub fn duration(&self, tier: MotionDuration) -> Duration {
        if self.reduced_motion {
            return Duration::ZERO;
        }
        match tier {
            MotionDuration::Fast => Duration::from_millis(100),
            MotionDuration::Normal => Duration::from_millis(180),
            MotionDuration::Emphasis => Duration::from_millis(260),
        }
    }

    pub fn allows_ambient(&self) -> bool {
        !self.reduced_motion
    }

    pub fn transition(&self, tier: MotionDuration) -> gpui_kit::base::motion::Transition {
        gpui_kit::base::motion::Transition::new(self.duration(tier))
    }
}

#[cfg(test)]
mod tests {
    use super::{MotionDuration, MotionPolicy};

    #[test]
    fn reduced_motion_zeroes_durations() {
        let policy = MotionPolicy {
            reduced_motion: true,
        };
        assert_eq!(
            policy.duration(MotionDuration::Normal),
            std::time::Duration::ZERO
        );
        assert!(!policy.allows_ambient());
    }

    #[test]
    fn standard_durations() {
        let policy = MotionPolicy::default();
        assert_eq!(policy.duration(MotionDuration::Fast).as_millis(), 100);
        assert_eq!(policy.duration(MotionDuration::Normal).as_millis(), 180);
        assert_eq!(policy.duration(MotionDuration::Emphasis).as_millis(), 260);
    }
}
