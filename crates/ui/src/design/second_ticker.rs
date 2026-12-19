use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::Context;

const SECOND: Duration = Duration::from_secs(1);

#[derive(Clone)]
pub(crate) struct SecondTicker {
    state: Rc<SecondTickerState>,
}

struct SecondTickerState {
    generation: Cell<u64>,
    earliest_start: Cell<Option<Instant>>,
}

impl SecondTicker {
    pub(crate) fn new() -> Self {
        Self {
            state: Rc::new(SecondTickerState {
                generation: Cell::new(0),
                earliest_start: Cell::new(None),
            }),
        }
    }

    pub(crate) fn stop(&self) {
        self.state
            .generation
            .set(self.state.generation.get().wrapping_add(1));
        self.state.earliest_start.set(None);
    }

    pub(crate) fn sync<T: 'static>(
        &self,
        earliest_start: Option<Instant>,
        cx: &mut Context<T>,
        refresh: impl Fn(&mut T, &mut Context<T>) -> Option<Instant> + 'static,
    ) {
        let Some(start) = earliest_start else {
            self.stop();
            return;
        };
        if self.state.earliest_start.get() == Some(start) {
            return;
        }
        let generation = self.state.generation.get().wrapping_add(1);
        self.state.generation.set(generation);
        self.state.earliest_start.set(Some(start));
        let ticker = self.clone();
        cx.spawn(async move |this, cx| {
            let mut start = start;
            loop {
                let delay = delay_to_next_second(start, cx.background_executor().now());
                cx.background_executor().timer(delay).await;
                if !ticker.is_current(generation) {
                    return;
                }
                let ticker_for_update = ticker.clone();
                let outcome = this.update(cx, |view, cx| {
                    if !ticker_for_update.is_current(generation) {
                        return None;
                    }
                    refresh(view, cx)
                });
                let Ok(Some(next_start)) = outcome else {
                    if ticker.is_current(generation) {
                        ticker.stop();
                    }
                    return;
                };
                if !ticker.is_current(generation) {
                    return;
                }
                ticker.state.earliest_start.set(Some(next_start));
                start = next_start;
            }
        })
        .detach();
    }

    fn is_current(&self, generation: u64) -> bool {
        self.state.generation.get() == generation
    }
}

fn delay_to_next_second(started: Instant, now: Instant) -> Duration {
    let elapsed = now.saturating_duration_since(started);
    SECOND.saturating_sub(Duration::from_nanos(u64::from(elapsed.subsec_nanos())))
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::delay_to_next_second;

    #[test]
    fn delay_reaches_the_next_whole_second_of_the_start() {
        let started = Instant::now();
        assert_eq!(
            delay_to_next_second(started, started),
            Duration::from_secs(1)
        );
        assert_eq!(
            delay_to_next_second(started, started + Duration::from_millis(250)),
            Duration::from_millis(750)
        );
        assert_eq!(
            delay_to_next_second(started, started + Duration::from_millis(1_250)),
            Duration::from_millis(750)
        );
        assert_eq!(
            delay_to_next_second(started, started + Duration::from_nanos(1_000_000_001)),
            Duration::from_nanos(999_999_999)
        );
    }
}
