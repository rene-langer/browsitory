//! Transfer progress passed on at a bounded rate (#1496). libgit2 reports progress about once
//! per object received or indexed and once per file checked out, millions of times for a large
//! clone; each report passed on is an IPC message and a render. Within one phase at most one
//! report is passed on per [`INTERVAL`], the latest; a report with the remote's own message, the
//! first of a phase and the last of a transfer always are.

use std::time::{Duration, Instant};

use git_core::remote::{TransferPhase, TransferProgress};

/// How often a transfer's progress is passed on at most, within one phase.
pub(crate) const INTERVAL: Duration = Duration::from_millis(100);

#[derive(Default)]
pub(crate) struct ProgressThrottle {
    /// When a report was last passed on.
    sent_at: Option<Instant>,
    /// The phase of the latest report.
    phase: Option<TransferPhase>,
    /// The latest report not passed on yet.
    held: Option<TransferProgress>,
}

impl ProgressThrottle {
    /// `progress`, reported at `now`: sends what is due, in order.
    pub(crate) fn offer(
        &mut self,
        progress: TransferProgress,
        now: Instant,
        send: &mut dyn FnMut(TransferProgress),
    ) {
        let new_phase = self.phase != Some(progress.phase);
        self.phase = Some(progress.phase);
        if new_phase || progress.message.is_some() {
            // What came before it is no longer the latest of its kind: passed on first.
            self.finish(send);
        } else if !self.due(now) {
            self.held = Some(progress);
            return;
        }
        // A report held back is superseded by this one.
        self.held = None;
        self.sent_at = Some(now);
        send(progress);
    }

    /// Sends the report held back once [`INTERVAL`] has passed since the last one sent.
    pub(crate) fn tick(&mut self, now: Instant, send: &mut dyn FnMut(TransferProgress)) {
        if self.held.is_some() && self.due(now) {
            self.sent_at = Some(now);
            self.finish(send);
        }
    }

    /// Sends the report held back, if any: the transfer ended, or a report that must not wait
    /// follows it.
    pub(crate) fn finish(&mut self, send: &mut dyn FnMut(TransferProgress)) {
        if let Some(held) = self.held.take() {
            send(held);
        }
    }

    fn due(&self, now: Instant) -> bool {
        self.sent_at
            .is_none_or(|at| now.saturating_duration_since(at) >= INTERVAL)
    }
}

#[cfg(test)]
mod tests {
    use git_core::remote::{TransferOperation, TransferPhase};

    use super::*;

    fn progress(phase: TransferPhase, current: usize) -> TransferProgress {
        TransferProgress {
            operation_id: "op".into(),
            operation: TransferOperation::Fetch,
            phase,
            current,
            total: 100_000,
            received_bytes: current * 10,
            message: None,
        }
    }

    fn message(text: &str) -> TransferProgress {
        TransferProgress {
            current: 0,
            total: 0,
            received_bytes: 0,
            message: Some(text.into()),
            ..progress(TransferPhase::Receiving, 0)
        }
    }

    #[test]
    fn many_callbacks_within_the_interval_send_the_first_and_the_last() {
        let start = Instant::now();
        let mut throttle = ProgressThrottle::default();
        let mut sent = Vec::new();

        for current in 1..=100_000 {
            // All within the first 100 ms.
            let now = start + Duration::from_micros(current as u64 / 2);
            throttle.offer(progress(TransferPhase::Receiving, current), now, &mut |p| {
                sent.push(p)
            });
        }
        throttle.finish(&mut |p| sent.push(p));

        assert_eq!(
            sent.iter().map(|p| p.current).collect::<Vec<_>>(),
            vec![1, 100_000]
        );
    }

    #[test]
    fn the_latest_held_back_is_sent_once_the_interval_passed() {
        let start = Instant::now();
        let mut throttle = ProgressThrottle::default();
        let mut sent = Vec::new();
        let mut send = |p: TransferProgress| sent.push(p.current);

        throttle.offer(progress(TransferPhase::Receiving, 1), start, &mut send);
        throttle.offer(
            progress(TransferPhase::Receiving, 2),
            start + Duration::from_millis(10),
            &mut send,
        );
        throttle.offer(
            progress(TransferPhase::Receiving, 3),
            start + Duration::from_millis(20),
            &mut send,
        );
        throttle.tick(start + Duration::from_millis(99), &mut send);
        throttle.tick(start + INTERVAL, &mut send);
        throttle.tick(start + Duration::from_millis(300), &mut send);
        throttle.offer(
            progress(TransferPhase::Receiving, 4),
            start + Duration::from_millis(301),
            &mut send,
        );
        throttle.finish(&mut send);

        // 3 at the tick; 4 is due at once, 200 ms after 3; nothing is sent twice.
        assert_eq!(sent, vec![1, 3, 4]);
    }

    #[test]
    fn a_phase_change_and_a_remote_message_are_sent_at_once_after_what_was_held_back() {
        let start = Instant::now();
        let mut throttle = ProgressThrottle::default();
        let mut sent = Vec::new();
        let mut send = |p: TransferProgress| sent.push((p.phase, p.current, p.message));
        let at = |ms| start + Duration::from_millis(ms);

        throttle.offer(progress(TransferPhase::Receiving, 1), at(0), &mut send);
        throttle.offer(progress(TransferPhase::Receiving, 2), at(1), &mut send);
        throttle.offer(progress(TransferPhase::Receiving, 22), at(2), &mut send);
        throttle.offer(message("Counting objects: 50%"), at(3), &mut send);
        throttle.offer(message("Counting objects: 51%"), at(4), &mut send);
        throttle.offer(progress(TransferPhase::Receiving, 3), at(5), &mut send);
        throttle.offer(progress(TransferPhase::Updating, 5), at(6), &mut send);
        throttle.offer(progress(TransferPhase::Updating, 6), at(7), &mut send);
        throttle.offer(progress(TransferPhase::Updating, 7), at(8), &mut send);
        throttle.finish(&mut send);

        use TransferPhase::{Receiving, Updating};
        assert_eq!(
            sent,
            vec![
                (Receiving, 1, None),
                (Receiving, 22, None),
                (Receiving, 0, Some("Counting objects: 50%".into())),
                (Receiving, 0, Some("Counting objects: 51%".into())),
                (Receiving, 3, None),
                (Updating, 5, None),
                (Updating, 7, None),
            ]
        );
    }

    #[test]
    fn nothing_held_back_sends_nothing_at_the_end() {
        let mut throttle = ProgressThrottle::default();
        let mut sent = Vec::new();

        throttle.offer(
            progress(TransferPhase::Receiving, 1),
            Instant::now(),
            &mut |p| sent.push(p.current),
        );
        throttle.finish(&mut |p| sent.push(p.current));
        throttle.finish(&mut |p| sent.push(p.current));

        assert_eq!(sent, vec![1]);
    }
}
