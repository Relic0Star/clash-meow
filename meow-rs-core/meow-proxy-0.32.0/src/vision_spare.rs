//! One unused, fully handshaken outer transport per active Vision adapter.
//! No VLESS header, destination or payload is sent until a real dial takes it.
use futures::FutureExt;
use meow_transport::Stream;
use parking_lot::Mutex;
use std::{future::Future, sync::Arc, time::Duration};
use tokio::{
    io::AsyncReadExt,
    sync::{watch, Semaphore},
    task::JoinHandle,
    time::{sleep_until, Instant},
};

const CONNECT_LIMIT: Duration = Duration::from_secs(3);
const IDLE_LIMIT: Duration = Duration::from_secs(4);
static CAPACITY: Semaphore = Semaphore::const_new(4);

type Outer = Box<dyn Stream>;

struct Ready {
    stream: Outer,
    expires: Instant,
}

struct Job {
    ready: Arc<Mutex<Option<Ready>>>,
    published: watch::Receiver<()>,
    task: JoinHandle<()>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[derive(Default)]
pub(super) struct Slot(Mutex<Option<Job>>);

impl Slot {
    /// Always polled alongside the foreground dial. A completed spare wins
    /// immediately. While it is being built either dial may finish first.
    pub(super) async fn claim(&self) -> Option<Outer> {
        let mut published = self.0.lock().as_ref()?.published.clone();
        published.changed().await.ok()?;
        let mut ready = {
            let mut slot = self.0.lock();
            let job = slot.as_ref()?;
            if !published.same_channel(&job.published) {
                return None;
            }
            let ready = job.ready.lock().take()?;
            *slot = None;
            ready
        };
        // Idle close, read error or unsolicited application bytes all mean
        // this transport is unsuitable. Pending is the only healthy result.
        if Instant::now() >= ready.expires
            || ready.stream.read(&mut [0u8; 1]).now_or_never().is_some()
        {
            return None;
        }
        Some(ready.stream)
    }

    pub(super) fn prepare(&self, dial: impl Future<Output = Option<Outer>> + Send + 'static) {
        let mut slot = self.0.lock();
        if slot.as_ref().is_some_and(|job| !job.task.is_finished()) {
            return;
        }
        let Ok(permit) = CAPACITY.try_acquire() else {
            return;
        };
        let ready = Arc::new(Mutex::new(None));
        let cell = Arc::clone(&ready);
        let (publish, published) = watch::channel(());
        let task = tokio::spawn(async move {
            let _permit = permit;
            let deadline = Instant::now() + CONNECT_LIMIT;
            let Ok(Some(stream)) = meow_common::dial::with_dial_deadline(deadline, dial).await
            else {
                return;
            };
            let expires = Instant::now() + IDLE_LIMIT;
            *cell.lock() = Some(Ready { stream, expires });
            publish.send_replace(());
            sleep_until(expires).await;
            cell.lock().take();
        });
        *slot = Some(Job {
            ready,
            published,
            task,
        });
    }

    pub(super) fn reset(&self) {
        *self.0.lock() = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{duplex, AsyncWriteExt};
    use tokio::task::yield_now;
    use tokio::time::advance;

    fn prepare(slot: &Slot) -> tokio::io::DuplexStream {
        let (stream, peer) = duplex(16);
        slot.prepare(async move { Some(Box::new(stream) as Outer) });
        peer
    }

    #[tokio::test(start_paused = true)]
    async fn single_use_and_expiry() {
        let slot = Slot::default();
        let _peer = prepare(&slot);
        assert!(slot.claim().now_or_never().is_none()); // work in progress
        yield_now().await;
        advance(Duration::from_secs(3)).await;
        assert!(slot.claim().await.is_some());
        assert!(slot.claim().await.is_none());
        yield_now().await;
        let mut peer = prepare(&slot);
        yield_now().await;
        advance(IDLE_LIMIT + Duration::from_millis(1)).await;
        yield_now().await;
        assert!(slot.claim().await.is_none());
        assert_eq!(peer.read(&mut [0]).await.unwrap(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn simultaneous_claims_and_reset_during_handshake() {
        let slot = Slot::default();
        let _peer = prepare(&slot);
        let (a, b) = tokio::join!(slot.claim(), slot.claim());
        assert_ne!(a.is_some(), b.is_some());
        yield_now().await;
        slot.prepare(std::future::pending());
        let pending = slot.claim();
        tokio::pin!(pending);
        assert!(pending.as_mut().now_or_never().is_none());
        slot.reset();
        yield_now().await;
        let _next_peer = prepare(&slot);
        yield_now().await;
        assert!(pending.await.is_none());
        assert!(slot.claim().await.is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn closed_or_dirty_stream_is_discarded() {
        let slot = Slot::default();
        drop(prepare(&slot));
        yield_now().await;
        assert!(slot.claim().await.is_none());
        yield_now().await;
        let mut peer = prepare(&slot);
        peer.write_all(b"x").await.unwrap();
        yield_now().await;
        assert!(slot.claim().await.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn failure_timeout_and_reset_allow_a_new_dial() {
        let slot = Slot::default();
        slot.prepare(async { None });
        yield_now().await;
        assert!(slot.claim().await.is_none());
        slot.prepare(std::future::pending());
        yield_now().await;
        let mut rejected = prepare(&slot);
        assert_eq!(rejected.read(&mut [0]).await.unwrap(), 0);
        advance(CONNECT_LIMIT + Duration::from_millis(1)).await;
        yield_now().await;
        let mut peer = prepare(&slot);
        yield_now().await;
        slot.reset();
        yield_now().await;
        assert!(slot.claim().await.is_none());
        assert_eq!(peer.read(&mut [0]).await.unwrap(), 0);
        let _peer = prepare(&slot);
        yield_now().await;
        assert!(slot.claim().await.is_some());
    }
}
