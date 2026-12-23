//! A single unused TLS session per active adapter. A background handshake
//! never sends proxy credentials, destination details or user data.
use crate::{dialer::TcpDialer, transport_chain::TransportChain};
use futures::FutureExt;
use meow_common::{AdapterType, ConnType, MeowError, Metadata, ProxyAdapter, Result};
use meow_transport::Stream;
use parking_lot::Mutex;
use smol_str::SmolStr;
use std::{future::Future, sync::Arc, time::Duration};
use tokio::{
    io::AsyncReadExt,
    sync::{watch, Semaphore, SemaphorePermit},
    task::JoinHandle,
    time::{sleep_until, Instant},
};

// Keep the original key so existing opt-outs also apply to new adapters.
pub(super) static PRECONNECT_ENABLED: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
    !matches!(
        std::env::var("MEOW_VISION_PRECONNECT").as_deref(),
        Ok("0" | "off" | "false")
    )
});

tokio::task_local! {
    static PREPARE_ONLY: ();
}

pub(super) fn selection_only(metadata: &Metadata) -> bool {
    metadata.dst_port == 0 && PREPARE_ONLY.try_with(|_| ()).is_ok()
}

// Enter via WrappedProxy so a manual pick observes per-node socket policy.
pub(super) async fn prepare_selected(proxy: &dyn ProxyAdapter) {
    let supported = match proxy.adapter_type() {
        AdapterType::Vless => true,
        #[cfg(feature = "trojan")]
        AdapterType::Trojan => true,
        _ => false,
    };
    if !supported
        || proxy.has_configured_dialer()
        || !*PRECONNECT_ENABLED
        || tokio::runtime::Handle::try_current().is_err()
    {
        return;
    }
    let metadata = Metadata::default();
    let _ = PREPARE_ONLY.scope((), proxy.dial_tcp(&metadata)).await;
}

pub(super) fn eligible(
    metadata: &Metadata,
    transport: &TransportChain,
    dialer: &dyn TcpDialer,
) -> bool {
    use meow_common::socket_protect as socket;
    // Inner also covers a relay's first hop, which may be user-classed.
    if metadata.is_internal()
        || metadata.conn_type == ConnType::Inner
        || !*PRECONNECT_ENABLED
        || dialer.is_proxy()
        || !transport.is_single_tls()
    {
        return false;
    }
    let opts = meow_common::dialer_opts();
    let fence = socket::resolution_fence();
    !opts.needs_socket2()
        && opts.ip_version == meow_common::IpVersion::Dual
        && !socket::in_dns_via_proxy_dial()
        && !fence.in_host_resolver
        && !fence.in_proxy_server_resolution
        && socket::resolution_family().is_none()
}

const CONNECT_LIMIT: Duration = Duration::from_secs(3);
// Only after a failed fresh dial. Never delay a successful foreground dial.
const RECOVERY_LIMIT: Duration = Duration::from_millis(250);
const IDLE_LIMIT: Duration = Duration::from_secs(4);
static CAPACITY: Semaphore = Semaphore::const_new(4);

type Outer = Box<dyn Stream>;

struct Ready {
    stream: Outer,
    expires: Instant,
    permit: SemaphorePermit<'static>,
}

pub(super) struct Connected {
    pub stream: Outer,
    pub tcp_ms: f64,
    pub transport_ms: f64,
    pub preconnected: bool,
}

// Only the direct, single TLS layer reaches this path. The future owns its
// endpoint and has no access to a proxy header, destination or user payload.
async fn dial_tls(
    server: SmolStr,
    port: u16,
    transport: Arc<TransportChain>,
    dialer: Arc<dyn TcpDialer>,
) -> Result<Connected> {
    let start = Instant::now();
    let raw = dialer
        .dial(&server, port, false)
        .await
        .map_err(MeowError::Io)?;
    let tcp_ms = start.elapsed().as_secs_f64() * 1000.0;
    let start = Instant::now();
    let stream = transport.connect(raw).await?;
    Ok(Connected {
        stream,
        tcp_ms,
        transport_ms: start.elapsed().as_secs_f64() * 1000.0,
        preconnected: false,
    })
}

fn spare(result: Result<Connected>) -> Option<Outer> {
    let mut stream = result.ok()?.stream;
    meow_transport::supports_raw_passthrough(&mut *stream).then_some(stream)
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
    fn take_ready(&self, published: &watch::Receiver<()>) -> Option<Ready> {
        let mut slot = self.0.lock();
        let job = slot.as_ref()?;
        if !published.same_channel(&job.published) {
            return None;
        }
        let mut ready = job.ready.lock().take()?;
        // Idle close, read error or unsolicited application bytes all mean
        // this transport is unsuitable. Pending is the only healthy result.
        if Instant::now() >= ready.expires
            || ready.stream.read(&mut [0u8; 1]).now_or_never().is_some()
        {
            *slot = None;
            return None;
        }
        Some(ready)
    }

    #[cfg(test)]
    async fn claim(&self) -> Option<Outer> {
        let mut published = self.0.lock().as_ref()?.published.clone();
        published.changed().await.ok()?;
        let ready = self.take_ready(&published)?;
        *self.0.lock() = None;
        Some(ready.stream)
    }

    pub(super) async fn connect_tls(
        &self,
        server: &SmolStr,
        port: u16,
        transport: &Arc<TransportChain>,
        dialer: &Arc<dyn TcpDialer>,
    ) -> Result<Connected> {
        let fresh = dial_tls(
            server.clone(),
            port,
            Arc::clone(transport),
            Arc::clone(dialer),
        );
        let published = self.0.lock().as_ref().map(|job| job.published.clone());
        let Some(mut published) = published else {
            return fresh.await;
        };
        let limit = Instant::now() + CONNECT_LIMIT;
        let deadline = meow_common::dial::dial_deadline().map_or(limit, |d| d.min(limit));
        let mut fresh = Box::pin(fresh);
        // A ready spare wins without polling fresh. When both are in flight,
        // hand the pinned, partially completed dial to the next request.
        let failure = tokio::select! {
            biased;
            changed = published.changed() => {
                if changed.is_err() {
                    return fresh.await;
                }
                None
            }
            result = &mut fresh => match result {
                Ok(connected) => return Ok(connected),
                Err(error) => {
                    // An in-flight spare may still work after a transient reset.
                    // Never poll the completed foreground future a second time.
                    let until = deadline.min(Instant::now() + RECOVERY_LIMIT);
                    if !matches!(tokio::time::timeout_at(until, published.changed()).await, Ok(Ok(()))) {
                        return Err(error);
                    }
                    Some(error)
                }
            },
        };
        let Some(ready) = self.take_ready(&published) else {
            return match failure {
                Some(error) => Err(error),
                None => fresh.await,
            };
        };
        let mut slot = self.0.lock();
        // A session reset between checkout and refill must win. Reuse the
        // original permit so even a full pool can rotate without a fifth job.
        if slot
            .as_ref()
            .is_some_and(|job| published.same_channel(&job.published))
        {
            *slot = if failure.is_some() {
                // Avoid another speculative dial while the endpoint is failing.
                None
            } else {
                Some(Self::spawn(ready.permit, deadline, async move {
                    spare(fresh.await)
                }))
            };
        }
        Ok(Connected {
            stream: ready.stream,
            tcp_ms: 0.0,
            transport_ms: 0.0,
            preconnected: true,
        })
    }

    pub(super) fn prepare_tls(
        &self,
        server: &SmolStr,
        port: u16,
        transport: &Arc<TransportChain>,
        dialer: &Arc<dyn TcpDialer>,
    ) {
        let dial = dial_tls(
            server.clone(),
            port,
            Arc::clone(transport),
            Arc::clone(dialer),
        );
        self.prepare(async move { spare(dial.await) });
    }

    fn prepare(&self, dial: impl Future<Output = Option<Outer>> + Send + 'static) {
        let mut slot = self.0.lock();
        if slot.as_ref().is_some_and(|job| !job.task.is_finished()) {
            return;
        }
        let Ok(permit) = CAPACITY.try_acquire() else {
            return;
        };
        *slot = Some(Self::spawn(permit, Instant::now() + CONNECT_LIMIT, dial));
    }

    fn spawn(
        permit: SemaphorePermit<'static>,
        deadline: Instant,
        dial: impl Future<Output = Option<Outer>> + Send + 'static,
    ) -> Job {
        let ready = Arc::new(Mutex::new(None));
        let cell = Arc::clone(&ready);
        let (publish, published) = watch::channel(());
        let task = tokio::spawn(async move {
            let Ok(Some(stream)) = meow_common::dial::with_dial_deadline(deadline, dial).await
            else {
                return;
            };
            let expires = Instant::now() + IDLE_LIMIT;
            *cell.lock() = Some(Ready {
                stream,
                expires,
                permit,
            });
            publish.send_replace(());
            sleep_until(expires).await;
            cell.lock().take();
        });
        Job {
            ready,
            published,
            task,
        }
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
