//! Packet pumps between a [`tun_rs::AsyncDevice`] and the lwIP netstack.
//!
//! [`lwip::NetStack`] is a `Stream`/`Sink` of raw IP packets (`Vec<u8>`),
//! while `tun-rs` exposes a packet-oriented `recv`/`send` pair. Two tasks
//! shuttle packets in each direction; either task exiting means the device
//! or the stack is gone, which `run()` treats as fatal for the listener.

use std::io;
use std::sync::Arc;

use futures::stream::{SplitSink, SplitStream};
use futures::{SinkExt, StreamExt};
use lwip::NetStack;
use tokio::task::JoinHandle;

use tokio::sync::mpsc;

use super::direct_udp;
use super::system::{Nat, Verdict};
use super::udp::{ReplyMsg, UdpPkt};
use super::vnet;
use super::TunDevice;

/// One IP packet. UDP/TCP over IPv4/v6 tops out below 64 KiB regardless of
/// the device MTU, and a fixed buffer sidesteps MTU-change races.
const PACKET_BUF: usize = 65535;

// Only the outbound pump owns the lease. Closing it waits for in-flight
// nonblocking writes before the stack signals shutdown. A parked flow never
// pins the Windows adapter across a configuration change.
#[cfg(windows)]
#[derive(Clone)]
pub(super) struct FastWriter {
    inner: Arc<WriterState>,
    // Each flow has its own clone. Only the last device write is shared.
    request_us: u64,
}

#[cfg(windows)]
struct WriterState {
    device: parking_lot::RwLock<Option<Arc<TunDevice>>>,
    epoch: std::time::Instant,
    last_reply: std::sync::atomic::AtomicU64,
}

#[cfg(windows)]
impl WriterState {
    fn now_us(&self) -> u64 {
        self.epoch.elapsed().as_micros() as u64
    }
}

#[cfg(windows)]
pub(super) struct WriteLease(pub(super) FastWriter);

#[cfg(windows)]
impl Drop for WriteLease {
    fn drop(&mut self) {
        self.0.inner.device.write().take();
    }
}

#[cfg(windows)]
fn next_ip_id() -> u16 {
    use std::sync::atomic::{AtomicU16, Ordering};
    static ID: AtomicU16 = AtomicU16::new(0);
    ID.fetch_add(1, Ordering::Relaxed)
}

#[cfg(windows)]
impl FastWriter {
    pub(super) fn new(device: &Arc<TunDevice>) -> Self {
        Self {
            inner: Arc::new(WriterState {
                device: parking_lot::RwLock::new(Some(device.clone())),
                epoch: std::time::Instant::now(),
                last_reply: std::sync::atomic::AtomicU64::new(0),
            }),
            request_us: 0,
        }
    }

    pub(super) fn requested(&mut self) {
        self.request_us = self.inner.now_us();
    }

    pub(super) async fn send(
        &self,
        data: &[u8],
        src: std::net::SocketAddr,
        dst: std::net::SocketAddr,
    ) -> bool {
        thread_local! {
            static FRAME: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
        }
        // Wintun 0.14.1 can miss the receive notification at the end of
        // its 100 us poll window (upstream ec0a6b98). A request/reply flow
        // can then stall until an unrelated packet arrives. Only yield in
        // that narrow transition, outside the device lock and frame borrow.
        use std::sync::atomic::Ordering::Relaxed;
        let state = &self.inner;
        let previous = state.last_reply.load(Relaxed);
        let in_transition = |now| {
            reply_transition(previous, self.request_us, now)
                && state.last_reply.load(Relaxed) == previous
        };
        let id = next_ip_id();
        loop {
            while in_transition(state.now_us()) {
                tokio::task::yield_now().await;
            }
            let result = FRAME.with_borrow_mut(|frame| {
                let mut ip_id = id;
                if !direct_udp::build(frame, false, data, src, dst, &mut ip_id) {
                    return Some(false);
                }
                let guard = state.device.read();
                let Some(device) = guard.as_ref() else {
                    return Some(false);
                };
                // A preemption or a large checksum can move the write into
                // the transition. Retry only before handing off the frame.
                let submitted = state.now_us();
                if in_transition(submitted) {
                    return None;
                }
                let sent = device.device.try_send(frame).is_ok();
                if sent {
                    // A delayed return must not advance another flow's clock.
                    state.last_reply.fetch_max(submitted, Relaxed);
                }
                Some(sent)
            });
            if let Some(sent) = result {
                return sent;
            }
        }
    }
}

#[cfg(windows)]
fn reply_transition(previous: u64, request: u64, now: u64) -> bool {
    // The driver starts polling after delivering a frame, which can be
    // later than our write. In request/reply traffic the next outbound
    // packet gives an upper estimate of that delay. Never keep extending
    // the window for a one-way stream or a stale flow.
    let gap = now.saturating_sub(previous);
    if previous == 0 || !(88..250).contains(&gap) {
        return false;
    }
    if request > previous {
        gap < 135 || now.saturating_sub(request) < 115
    } else {
        gap < 165
    }
}

/// What one pump task owns: its handle on the device and its half of the
/// netstack.
///
/// **Field order is load-bearing** (fields drop in declaration order): the
/// device handle must go before the stack half. Listener teardown aborts
/// the pumps and then waits for the lwIP core's `core_done`, which fires
/// once both stack halves are gone; a config reload builds the successor
/// listener right after. The last `Arc<TunDevice>` — whose drop deletes the
/// routes and closes the device — therefore has to be released *before*
/// the half that lets `core_done` fire. The other way round the old device
/// outlived `core_done` for as long as its route deletes took and the
/// successor's device create raced it: `EBUSY` on the configured name, a
/// 500 ms retry and a device renamed `meow-tun-1` (6 of 10 global-scope
/// restarts with four `/1` routes to delete, #375).
struct PumpEnd<D, H> {
    #[cfg(windows)]
    _lease: Option<WriteLease>,
    device: D,
    half: H,
}

/// UDP carried between the pumps and the flow table without lwIP
/// (`tun.stack: system`).
pub(super) struct DirectUdp {
    #[cfg(windows)]
    pub(super) lease: WriteLease,
    pub(super) incoming: mpsc::Sender<UdpPkt>,
    pub(super) replies: mpsc::Receiver<ReplyMsg>,
}

/// `nat` (`tun.stack: system`) translates TCP in place and writes it back
/// to the device; with `udp` UDP goes straight to the flow table and its
/// replies straight to the device. Everything else goes to lwIP as before.
pub(super) fn spawn_pumps(
    device: Arc<TunDevice>,
    stack: NetStack,
    nat: Option<Arc<Nat>>,
    udp: Option<DirectUdp>,
) -> (JoinHandle<io::Result<()>>, JoinHandle<io::Result<()>>) {
    let vnet = vnet_framing(&device);
    let (stack_sink, stack_stream) = stack.split();
    #[cfg(windows)]
    let mut lease = None;
    let (udp_in, udp_replies) = udp.map_or((None, None), |u| {
        #[cfg(windows)]
        {
            lease = Some(u.lease);
        }
        (Some(u.incoming), Some(u.replies))
    });
    let inbound = tokio::spawn(device_to_stack(
        PumpEnd {
            #[cfg(windows)]
            _lease: None,
            device: Arc::clone(&device),
            half: stack_sink,
        },
        nat,
        udp_in,
        vnet,
    ));
    let outbound = tokio::spawn(stack_to_device(
        PumpEnd {
            #[cfg(windows)]
            _lease: lease,
            device,
            half: stack_stream,
        },
        udp_replies,
        vnet,
    ));
    (inbound, outbound)
}

/// Whether the device frames every packet with a virtio-net header
/// (`IFF_VNET_HDR`, opened with offload for the system stack).
fn vnet_framing(device: &TunDevice) -> bool {
    #[cfg(target_os = "linux")]
    {
        device.device.tcp_gso()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = device;
        false
    }
}

/// device → stack. The per-packet `to_vec` is imposed by the netstack's
/// `Sink<Vec<u8>>` API; this path is not covered by the zero-alloc relay
/// invariant (ADR-0008), which starts at the terminated TCP stream.
///
/// With `nat` (`tun.stack: system`) TCP is translated in place and written
/// straight back to the device. With `vnet` every read carries a
/// virtio-net header: a translated packet goes back with its header as is
/// — a TSO/GRO aggregate stays one write — while lwIP gets plain packets,
/// segmented and checksummed ([`vnet::to_plain`]).
///
/// `end` is only ever borrowed: moving its fields out into locals would
/// give them the locals' drop order (reverse of declaration) and undo
/// [`PumpEnd`]'s ordering.
async fn device_to_stack(
    mut end: PumpEnd<Arc<TunDevice>, SplitSink<NetStack, Vec<u8>>>,
    nat: Option<Arc<Nat>>,
    udp: Option<mpsc::Sender<UdpPkt>>,
    vnet: bool,
) -> io::Result<()> {
    let hdr_len = if vnet { vnet::HDR_LEN } else { 0 };
    // A virtio frame is the header plus up to 64 KiB.
    let mut buf = vec![0u8; hdr_len + PACKET_BUF + usize::from(vnet)];
    loop {
        // Windows has exactly one device reader. poll_recv reuses the
        // device's interrupt event instead of creating two cancellation
        // events on every empty ring. AsyncDevice::drop wakes that reader.
        #[cfg(windows)]
        let n = std::future::poll_fn(|cx| end.device.device.poll_recv(cx, &mut buf)).await?;
        #[cfg(not(windows))]
        let n = end.device.device.recv(&mut buf).await?;
        if n <= hdr_len {
            continue;
        }
        let partial = vnet && vnet::needs_csum(&buf[..hdr_len]);
        if let Some(nat) = &nat {
            match nat.translate(&mut buf[hdr_len..n], partial) {
                Verdict::Write => {
                    // `send` waits for device queue space — a blocking
                    // write like mihomo's system stack does; the pause
                    // back-pressures this read loop and TCP flow control
                    // absorbs it. Only a real send failure drops the packet.
                    if let Err(e) = end.device.device.send(&buf[..n]).await {
                        tracing::debug!("tun system stack: device write failed: {e}");
                    }
                    continue;
                }
                Verdict::Drop => continue,
                Verdict::Stack => {}
            }
        }
        if let Some(udp) = &udp {
            if direct_udp::is_udp(&buf[hdr_len..n]) {
                if !vnet || vnet::is_single(&buf[..hdr_len]) {
                    deliver_udp(udp, &buf[hdr_len..n]);
                } else {
                    for pkt in vnet::to_plain(&mut buf[..n]) {
                        deliver_udp(udp, &pkt);
                    }
                }
                continue;
            }
        }
        if vnet {
            for pkt in vnet::to_plain(&mut buf[..n]) {
                end.half
                    .send(pkt)
                    .await
                    .map_err(|e| io::Error::other(format!("netstack ingress closed: {e}")))?;
            }
            continue;
        }
        end.half
            .send(buf[..n].to_vec())
            .await
            .map_err(|e| io::Error::other(format!("netstack ingress closed: {e}")))?;
    }
}

/// Hand one plain UDP packet to the flow table; a full queue drops it, as
/// a socket buffer would.
fn deliver_udp(udp: &mpsc::Sender<UdpPkt>, pkt: &[u8]) {
    if let direct_udp::Parsed::Udp(d) = direct_udp::parse(pkt) {
        let _ = udp.try_send(d);
    }
}

/// stack → device. Borrows `end` for the same reason as [`device_to_stack`].
/// With `vnet` each packet goes out behind a virtio-net header (no GSO;
/// lwIP's checksums complete, direct UDP's left to the kernel). `udp`
/// carries the flow table's replies (system stack), built into packets
/// here.
async fn stack_to_device(
    mut end: PumpEnd<Arc<TunDevice>, SplitStream<NetStack>>,
    mut udp: Option<mpsc::Receiver<ReplyMsg>>,
    vnet: bool,
) -> io::Result<()> {
    let mut framed = Vec::new();
    #[cfg(not(windows))]
    let mut ip_id = 0u16;
    loop {
        let reply = async {
            match udp.as_mut() {
                Some(rx) => rx.recv().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            pkt = end.half.next() => {
                let Some(pkt) = pkt else { break };
                let pkt = pkt?;
                if vnet {
                    framed.clear();
                    framed.resize(vnet::HDR_LEN, 0);
                    framed.extend_from_slice(&pkt);
                    end.device.device.send(&framed).await?;
                } else {
                    end.device.device.send(&pkt).await?;
                }
            }
            reply = reply => {
                // `(payload, src, dst)`: appear as `src`, deliver to `dst`.
                let Some((data, src, dst)) = reply else {
                    udp = None;
                    continue;
                };
                #[cfg(windows)]
                let mut ip_id = next_ip_id();
                if direct_udp::build(&mut framed, vnet, &data, src, dst, &mut ip_id) {
                    // The send waits for queue space like the TCP arm
                    // above — the bounded reply queue absorbs bursts;
                    // only a real send failure drops the datagram.
                    if let Err(e) = end.device.device.send(&framed).await {
                        tracing::debug!("tun UDP: device write failed: {e}");
                    }
                }
            }
        }
    }
    Err(io::Error::other("netstack egress closed"))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::PumpEnd;

    #[cfg(windows)]
    #[test]
    fn reply_transition_skips_cold_writes_bursts_and_normal_game_intervals() {
        use super::reply_transition;
        assert!(!reply_transition(0, 50, 105));
        assert!(!reply_transition(1000, 900, 999));
        for gap in [0, 1, 20, 87, 165, 300, 1000, 8000] {
            assert!(!reply_transition(1000, 900, 1000 + gap));
        }
        for gap in [88, 100, 115, 145, 164] {
            assert!(reply_transition(1000, 900, 1000 + gap));
        }
        // A delayed delivery put the transition beyond the fixed estimate.
        assert!(reply_transition(1000, 1090, 1168));
        assert!(!reply_transition(1000, 1090, 1205));
        assert!(!reply_transition(1000, 1030, 1145));
        assert!(!reply_transition(1000, 1240, 1250));
        assert!(!reply_transition(1000, 8960, 9000));
        // The first check can pass just before frame assembly and the
        // second one can detect that the poll window is now ending.
        assert!(!reply_transition(1000, 1060, 1083));
        assert!(reply_transition(1000, 1060, 1104));
        assert!(!reply_transition(1000, 1060, 1175));
    }

    struct Recorder(&'static str, Arc<Mutex<Vec<&'static str>>>);

    impl Drop for Recorder {
        fn drop(&mut self) {
            self.1.lock().unwrap().push(self.0);
        }
    }

    /// The pump shape: an async fn that owns a `PumpEnd`, borrows its
    /// fields and is dropped (aborted) while suspended.
    async fn parked(mut end: PumpEnd<Recorder, Recorder>) {
        let _borrows = (&end.device, &mut end.half);
        std::future::pending::<()>().await;
    }

    /// Teardown ordering behind global-scope restarts (#375): an aborted
    /// pump must release the device before its stack half, so the device
    /// is closed by the time `core_done` lets a successor be built.
    #[tokio::test]
    async fn aborted_pump_releases_the_device_before_its_stack_half() {
        let order = Arc::new(Mutex::new(Vec::new()));
        let task = tokio::spawn(parked(PumpEnd {
            #[cfg(windows)]
            _lease: None,
            device: Recorder("device", Arc::clone(&order)),
            half: Recorder("stack half", Arc::clone(&order)),
        }));
        tokio::task::yield_now().await;
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        assert_eq!(*order.lock().unwrap(), ["device", "stack half"]);
    }
}
