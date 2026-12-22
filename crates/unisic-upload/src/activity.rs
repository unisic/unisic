//! What wakes the header's pills: they look at the uploads here and at page-record's saves
//! and recorder only while one of those runs, and sleep until the next one begins.
use async_channel::{Receiver, Sender, bounded};
use std::sync::LazyLock;

// One place: starts nobody has looked at yet are one wake. One window waits, the main one.
static BEGAN: LazyLock<(Sender<()>, Receiver<()>)> = LazyLock::new(|| bounded(1));

/// From any thread, once the work can be seen (`in_flight`, `page_record::saving`).
pub fn begin() {
    let _ = BEGAN.0.try_send(());
}

/// Until something begins; at once when something did since the last call.
pub async fn began() {
    let _ = BEGAN.1.recv().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_nobody_waited_for_is_kept_and_many_are_one() {
        // Other tests of this crate upload, and an upload begins too.
        let kept = || (0..100).any(|_| {
            begin();
            begin();
            BEGAN.1.try_recv().is_ok() && BEGAN.1.is_empty()
        });
        assert!(kept());
    }
}
