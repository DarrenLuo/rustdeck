//! Desktop media queues, per-display recovery, adaptive FPS and peer-to-browser forwarding.

use super::input::forward_clipboard_to_browser;
use super::protocol::{audio_packet, cursor_packet, video_packet};
use super::{PeerReader, write_ws_batch};
use crate::remote::wire::{
    OptionConfig, PeerMessage, PeerMisc, encode_misc_option, encode_misc_refresh_video,
    encode_test_delay,
};
use crate::wire_transport::now_millis;
use axum::extract::ws::{Message as WsMessage, WebSocket};
use futures_util::SinkExt;
use futures_util::stream::SplitSink;
use serde_json::json;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc::error::{TryRecvError, TrySendError};
use tokio::sync::{Notify, mpsc, watch};
use tokio::time::Instant;
use tracing::debug;

const WS_VIDEO_QUEUE: usize = 16;
const MAX_AUDIO_FRAME_BYTES: usize = 64 * 1024;
const DROP_KEYFRAME_REFRESH_COOLDOWN: Duration = Duration::from_secs(1);
const KEYFRAME_RETRY_INTERVAL: Duration = Duration::from_millis(1500);
pub(super) const QOS_INTERVAL: Duration = Duration::from_secs(2);
const FPS_RECOVERY_INTERVAL: Duration = Duration::from_secs(4);

pub(super) struct AdaptiveFpsController {
    base_fps: i32,
    current_fps: i32,
    min_fps: i32,
    last_change: Instant,
    last_congestion: Instant,
    retry_congestion: bool,
}

impl AdaptiveFpsController {
    pub(super) fn new(base_fps: i32) -> Self {
        let now = Instant::now();
        Self {
            base_fps,
            current_fps: base_fps,
            min_fps: 10,
            last_change: now,
            last_congestion: now,
            retry_congestion: false,
        }
    }

    pub(super) fn on_quality_change(&mut self, new_base_fps: i32) {
        *self = Self::new(new_base_fps);
    }

    pub(super) fn update(&mut self, now: Instant, congested: bool, ctrl: &mpsc::Sender<Vec<u8>>) {
        let next = if congested || self.retry_congestion {
            self.last_congestion = now;
            if self.current_fps <= self.min_fps || now - self.last_change < QOS_INTERVAL {
                return;
            }
            (self.current_fps * 2 / 3).max(self.min_fps)
        } else {
            if self.current_fps >= self.base_fps
                || now - self.last_congestion < FPS_RECOVERY_INTERVAL
                || now - self.last_change < FPS_RECOVERY_INTERVAL
            {
                return;
            }
            (self.current_fps + 5).min(self.base_fps)
        };
        let option = encode_misc_option(&OptionConfig {
            custom_fps: next,
            ..Default::default()
        });
        match ctrl.try_send(option) {
            Ok(()) => {
                self.current_fps = next;
                self.last_change = now;
                self.retry_congestion = false;
            }
            Err(err) => {
                // Recovery is retried on every clean tick. A drop may only be reported once.
                self.retry_congestion = next < self.current_fps;
                debug!(custom_fps = next, %err, "Could not queue adaptive FPS update");
            }
        }
    }
}

#[derive(Default)]
struct VideoQueueState {
    frames: VecDeque<(i32, WsMessage)>,
    closed: bool,
}

#[derive(Default)]
pub(super) struct VideoFrameQueue {
    state: Mutex<VideoQueueState>,
    ready: Notify,
}

pub(super) struct VideoQueueSender(Arc<VideoFrameQueue>);
pub(super) struct VideoQueueReceiver(Arc<VideoFrameQueue>);

impl VideoFrameQueue {
    pub(super) fn channel() -> (VideoQueueSender, VideoQueueReceiver) {
        let queue = Arc::new(Self::default());
        (VideoQueueSender(queue.clone()), VideoQueueReceiver(queue))
    }
}

#[derive(Debug, PartialEq)]
enum VideoPush {
    Queued,
    Dropped(i32),
    Closed,
}

impl VideoQueueSender {
    pub(super) fn evict_other_displays(&self, active_display: i32) {
        self.0
            .state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .frames
            .retain(|(id, _)| *id == active_display);
    }

    fn push(&self, display: i32, key: bool, msg: WsMessage) -> VideoPush {
        let mut state = self.0.state.lock().unwrap_or_else(|p| p.into_inner());
        if state.closed {
            return VideoPush::Closed;
        }
        if key {
            state.frames.retain(|(id, _)| *id != display);
        }
        let mut result = VideoPush::Queued;
        if state.frames.len() >= WS_VIDEO_QUEUE {
            if !key {
                return VideoPush::Dropped(display);
            }
            // The evicted display will need its own recovery keyframe.
            if let Some((evicted, _)) = state.frames.pop_front() {
                result = VideoPush::Dropped(evicted);
            }
        }
        state.frames.push_back((display, msg));
        drop(state);
        self.0.ready.notify_one();
        result
    }
}

impl Drop for VideoQueueSender {
    fn drop(&mut self) {
        self.0
            .state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .closed = true;
        self.0.ready.notify_one();
    }
}

impl VideoQueueReceiver {
    fn try_recv(&mut self) -> Result<WsMessage, TryRecvError> {
        let mut state = self.0.state.lock().unwrap_or_else(|p| p.into_inner());
        match state.frames.pop_front() {
            Some((_, msg)) => Ok(msg),
            None if state.closed => Err(TryRecvError::Disconnected),
            None => Err(TryRecvError::Empty),
        }
    }

    async fn recv(&mut self) -> Option<WsMessage> {
        loop {
            match self.try_recv() {
                Ok(msg) => return Some(msg),
                Err(TryRecvError::Disconnected) => return None,
                Err(TryRecvError::Empty) => self.0.ready.notified().await,
            }
        }
    }
}

impl Drop for VideoQueueReceiver {
    fn drop(&mut self) {
        self.0
            .state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .closed = true;
    }
}

#[derive(Default)]
struct KeyframeRecovery {
    // A pending request also marks the display's delta chain as broken.
    pending_refresh: HashMap<i32, Instant>,
    // A keyframe can arrive before the request cooldown expires.
    cooldowns: HashMap<i32, Instant>,
}

impl KeyframeRecovery {
    fn clear_other_displays(&mut self, active_display: i32) {
        self.pending_refresh.retain(|&id, _| id == active_display);
        self.cooldowns.retain(|&id, _| id == active_display);
    }

    fn request(id: i32, ctrl: &mpsc::Sender<Vec<u8>>) -> Instant {
        if let Err(err) = ctrl.try_send(encode_misc_refresh_video(Some(id))) {
            debug!(display = id, %err, "Could not queue video refresh, will retry");
        }
        Instant::now()
    }

    fn on_drop(&mut self, display: i32, ctrl: &mpsc::Sender<Vec<u8>>) {
        self.pending_refresh.entry(display).or_insert_with(|| {
            if let Some(last) = self.cooldowns.remove(&display)
                && last.elapsed() < DROP_KEYFRAME_REFRESH_COOLDOWN
            {
                return last;
            }
            Self::request(display, ctrl)
        });
    }

    fn on_keyframe(&mut self, display: i32) {
        if let Some(last) = self.pending_refresh.remove(&display) {
            self.cooldowns.insert(display, last);
        }
    }

    async fn retry(&mut self, ctrl: &mpsc::Sender<Vec<u8>>) {
        let Some(&oldest) = self.pending_refresh.values().min() else {
            return std::future::pending().await;
        };
        tokio::time::sleep_until(oldest + KEYFRAME_RETRY_INTERVAL).await;
        for (&display, last) in &mut self.pending_refresh {
            if last.elapsed() >= KEYFRAME_RETRY_INTERVAL {
                *last = Self::request(display, ctrl);
            }
        }
    }
}

enum BulkQueue {
    File(mpsc::Receiver<WsMessage>),
    Video(VideoQueueReceiver),
}

impl BulkQueue {
    async fn recv(&mut self) -> Option<WsMessage> {
        match self {
            Self::File(rx) => rx.recv().await,
            Self::Video(rx) => rx.recv().await,
        }
    }

    fn try_recv(&mut self) -> Result<WsMessage, TryRecvError> {
        match self {
            Self::File(rx) => rx.try_recv(),
            Self::Video(rx) => rx.try_recv(),
        }
    }
}

struct DesktopWsQueues {
    ctrl: mpsc::Receiver<WsMessage>,
    audio: mpsc::Receiver<WsMessage>,
    // File and video swap priority after the preferred one supplies a frame.
    next_bulk: BulkQueue,
    other_bulk: BulkQueue,
}

impl DesktopWsQueues {
    async fn recv(&mut self) -> Option<WsMessage> {
        tokio::select! {
            biased;
            Some(msg) = self.ctrl.recv() => Some(msg),
            Some(msg) = self.audio.recv() => Some(msg),
            Some(msg) = self.next_bulk.recv() => {
                std::mem::swap(&mut self.next_bulk, &mut self.other_bulk);
                Some(msg)
            }
            Some(msg) = self.other_bulk.recv() => Some(msg),
            else => None,
        }
    }

    fn try_recv(&mut self) -> Option<WsMessage> {
        if let Ok(msg) = self.ctrl.try_recv().or_else(|_| self.audio.try_recv()) {
            return Some(msg);
        }
        if let Ok(msg) = self.next_bulk.try_recv() {
            std::mem::swap(&mut self.next_bulk, &mut self.other_bulk);
            return Some(msg);
        }
        self.other_bulk.try_recv().ok()
    }
}

/// Control precedes Opus, then file and video frames alternate.
pub(super) async fn write_browser(
    mut ws_sink: SplitSink<WebSocket, WsMessage>,
    ctrl: mpsc::Receiver<WsMessage>,
    audio: mpsc::Receiver<WsMessage>,
    file: mpsc::Receiver<WsMessage>,
    video: VideoQueueReceiver,
) -> Result<(), String> {
    let mut queues = DesktopWsQueues {
        ctrl,
        audio,
        next_bulk: BulkQueue::File(file),
        other_bulk: BulkQueue::Video(video),
    };
    while let Some(msg) = queues.recv().await {
        write_ws_batch(&mut ws_sink, msg, || queues.try_recv()).await?;
    }
    ws_sink
        .close()
        .await
        .map_err(|err| format!("WebSocket close failed: {err}"))
}

pub(super) struct PeerOutput {
    pub(super) ctrl: mpsc::Sender<WsMessage>,
    pub(super) audio: mpsc::Sender<WsMessage>,
    pub(super) video: Arc<VideoQueueSender>,
    pub(super) video_drops: Arc<AtomicU64>,
}

/// Read peer messages independently of the supervisor. A stalled browser
/// must not block kick, expiry or writer failure handling.
pub(super) async fn forward_peer(
    mut peer_reader: PeerReader,
    peer_ctrl: mpsc::Sender<Vec<u8>>,
    mut display_rx: watch::Receiver<i32>,
    output: PeerOutput,
    read_only: bool,
) -> String {
    let mut close_reason = "Peer closed connection".to_string();
    let mut recovery = KeyframeRecovery::default();

    loop {
        let message = tokio::select! {
            biased;
            _ = display_rx.changed() => {
                recovery.clear_other_displays(*display_rx.borrow_and_update());
                continue;
            }
            () = recovery.retry(&peer_ctrl) => continue,
            message = peer_reader.next_message() => message,
        };
        match message {
            Ok(Some(PeerMessage::VideoFrame {
                display,
                codec,
                frames,
            })) => {
                for frame in frames {
                    if frame.key {
                        recovery.on_keyframe(display);
                    } else if recovery.pending_refresh.contains_key(&display) {
                        // Wait for the requested recovery keyframe instead of feeding
                        // broken delta chains to WebCodecs / MSE.
                        continue;
                    }

                    let ws_msg = video_packet(display, codec, &frame);

                    match output.video.push(display, frame.key, ws_msg) {
                        VideoPush::Queued => {}
                        VideoPush::Dropped(id) => {
                            output.video_drops.fetch_add(1, Ordering::Relaxed);
                            recovery.on_drop(id, &peer_ctrl);
                        }
                        VideoPush::Closed => return "Browser disconnected".to_owned(),
                    }
                }
            }
            Ok(Some(PeerMessage::AudioFrame(data))) => {
                if !data.is_empty() && data.len() <= MAX_AUDIO_FRAME_BYTES {
                    // Drop congested audio without consuming any video capacity.
                    if let Err(TrySendError::Closed(_)) = output.audio.try_send(audio_packet(&data))
                    {
                        return "Browser disconnected".to_owned();
                    }
                }
            }
            Ok(Some(PeerMessage::CursorData {
                id,
                hotx,
                hoty,
                width,
                height,
                colors,
            })) => {
                if let Some(packet) = cursor_packet(id, hotx, hoty, width, height, colors) {
                    let _ = output.ctrl.try_send(packet);
                }
            }
            Ok(Some(PeerMessage::CursorPosition { x, y })) => {
                let _ = output.ctrl.try_send(WsMessage::Text(
                    json!({ "type": "cursor_pos", "x": x, "y": y })
                        .to_string()
                        .into(),
                ));
            }
            Ok(Some(PeerMessage::CursorId(id))) => {
                let _ = output.ctrl.try_send(WsMessage::Text(
                    json!({ "type": "cursor_id", "id": id.to_string() })
                        .to_string()
                        .into(),
                ));
            }
            Ok(Some(PeerMessage::Clipboard(cb))) if !read_only => {
                forward_clipboard_to_browser(&cb, &output.ctrl);
            }
            Ok(Some(PeerMessage::MultiClipboards(list))) if !read_only => {
                for cb in &list {
                    forward_clipboard_to_browser(cb, &output.ctrl);
                }
            }
            Ok(Some(PeerMessage::TestDelay { time, from_client })) => {
                if !from_client {
                    // Remote host QoS delay probe: echo back immediately on high-priority
                    // channel so video_qos keeps full FPS (30-60) instead of throttling to 5.
                    let _ = peer_ctrl.try_send(encode_test_delay(time, false));
                } else if time > 0 {
                    let rtt = now_millis().saturating_sub(time).max(0);
                    let _ = output.ctrl.try_send(WsMessage::Text(
                        json!({ "type": "rtt", "rtt_ms": rtt }).to_string().into(),
                    ));
                }
            }
            Ok(Some(PeerMessage::Misc(PeerMisc::SwitchDisplay(sd)))) => {
                output.video.evict_other_displays(sd.display);
                recovery.clear_other_displays(sd.display);
                let _ = output
                    .ctrl
                    .send(WsMessage::Text(
                        json!({ "type": "display_changed", "display": sd })
                            .to_string()
                            .into(),
                    ))
                    .await;
            }
            Ok(Some(PeerMessage::Misc(PeerMisc::AudioFormat {
                sample_rate,
                channels,
            }))) => {
                let _ = output
                    .ctrl
                    .send(WsMessage::Text(
                        json!({
                            "type": "audio_format",
                            "sample_rate": sample_rate,
                            "channels": channels
                        })
                        .to_string()
                        .into(),
                    ))
                    .await;
            }
            Ok(Some(PeerMessage::Misc(PeerMisc::CloseReason(reason)))) => {
                close_reason = if reason.is_empty() {
                    "Session closed by remote peer".to_string()
                } else {
                    reason
                };
                let _ = output
                    .ctrl
                    .send(WsMessage::Text(
                        json!({ "type": "closed", "reason": close_reason })
                            .to_string()
                            .into(),
                    ))
                    .await;
                break;
            }
            Ok(Some(PeerMessage::Misc(PeerMisc::PrivacyModeState { state, details }))) => {
                let _ = output.ctrl.try_send(WsMessage::Text(
                    json!({ "type": "privacy_mode", "state": state, "details": details })
                        .to_string()
                        .into(),
                ));
            }
            Ok(Some(PeerMessage::Misc(PeerMisc::Uac(active)))) => {
                let _ = output.ctrl.try_send(WsMessage::Text(
                    json!({ "type": "uac", "active": active })
                        .to_string()
                        .into(),
                ));
            }
            Ok(Some(PeerMessage::MessageBox {
                msgtype,
                title,
                text,
            })) => {
                let _ = output.ctrl.try_send(WsMessage::Text(
                    json!({ "type": "notice", "msgtype": msgtype, "title": title, "text": text })
                        .to_string()
                        .into(),
                ));
            }
            Ok(Some(PeerMessage::PeerInfo(pi))) => {
                let _ = output
                    .ctrl
                    .send(WsMessage::Text(
                        json!({ "type": "peer_info", "peer_info": pi })
                            .to_string()
                            .into(),
                    ))
                    .await;
            }
            Ok(Some(_)) => {}
            Ok(None) => break,
            Err(err) => {
                close_reason = err;
                let _ = output
                    .ctrl
                    .send(WsMessage::Text(
                        json!({ "type": "error", "message": close_reason })
                            .to_string()
                            .into(),
                    ))
                    .await;
                break;
            }
        }
    }
    close_reason
}

#[cfg(test)]
mod tests {
    use super::super::{WS_AUDIO_QUEUE, WS_CTRL_QUEUE, WS_FILE_QUEUE};
    use super::*;

    #[tokio::test]
    async fn full_video_queue_does_not_block_audio_or_reorder_control() {
        let (ctrl_tx, ctrl) = mpsc::channel(WS_CTRL_QUEUE);
        let (audio_tx, audio) = mpsc::channel(WS_AUDIO_QUEUE);
        let (file_tx, file) = mpsc::channel(WS_FILE_QUEUE);
        let (video_tx, video) = VideoFrameQueue::channel();
        let mut queues = DesktopWsQueues {
            ctrl,
            audio,
            next_bulk: BulkQueue::File(file),
            other_bulk: BulkQueue::Video(video),
        };
        let packet = |tag| WsMessage::Binary(vec![tag].into());
        for _ in 0..WS_VIDEO_QUEUE {
            assert_eq!(video_tx.push(0, false, packet(0x01)), VideoPush::Queued);
        }
        assert_eq!(video_tx.push(0, false, packet(0x01)), VideoPush::Dropped(0));
        audio_tx.try_send(packet(0x03)).unwrap();
        file_tx.try_send(packet(0x04)).unwrap();
        file_tx.try_send(packet(0x04)).unwrap();
        let format = WsMessage::Text("audio_format".into());
        ctrl_tx.try_send(format.clone()).unwrap();
        assert_eq!(queues.recv().await, Some(format));
        assert_eq!(queues.try_recv(), Some(packet(0x03)));
        assert_eq!(queues.try_recv(), Some(packet(0x04)));
        audio_tx.try_send(packet(0x03)).unwrap();
        assert_eq!(queues.recv().await, Some(packet(0x03)));
        assert_eq!(queues.recv().await, Some(packet(0x01)));
        assert_eq!(queues.try_recv(), Some(packet(0x04)));
        assert_eq!(queues.try_recv(), Some(packet(0x01)));
    }

    #[tokio::test]
    async fn keyframe_replaces_only_its_displays_backlog_when_full() {
        let (tx, mut rx) = VideoFrameQueue::channel();
        let packet = |n: usize| WsMessage::Binary(vec![n as u8].into());
        for i in 0..WS_VIDEO_QUEUE {
            assert_eq!(tx.push((i % 2) as i32, i < 2, packet(i)), VideoPush::Queued);
        }
        assert_eq!(tx.push(0, true, packet(99)), VideoPush::Queued);
        drop(tx);
        for i in (1..WS_VIDEO_QUEUE).step_by(2) {
            assert_eq!(rx.recv().await, Some(packet(i)));
        }
        assert_eq!(rx.recv().await, Some(packet(99)));
        assert_eq!(rx.recv().await, None);
    }

    #[test]
    fn display_switch_preserves_only_selected_frames_and_refresh_state() {
        let (tx, mut rx) = VideoFrameQueue::channel();
        let mut recovery = KeyframeRecovery::default();
        let packet = |tag| WsMessage::Binary(vec![tag].into());
        for i in 0..WS_VIDEO_QUEUE {
            let display = (i % 2) as i32;
            assert_eq!(tx.push(display, i < 2, packet(i as u8)), VideoPush::Queued);
        }
        let now = Instant::now();
        recovery.pending_refresh.extend([(0, now), (1, now)]);
        recovery.cooldowns.extend([(1, now), (2, now)]);
        tx.evict_other_displays(1);
        recovery.clear_other_displays(1);

        for i in (1..WS_VIDEO_QUEUE).step_by(2) {
            assert_eq!(rx.try_recv(), Ok(packet(i as u8)));
        }
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
        assert_eq!(recovery.pending_refresh, HashMap::from([(1, now)]));
        assert_eq!(recovery.cooldowns, HashMap::from([(1, now)]));
    }

    #[test]
    fn new_display_keyframe_evicts_oldest_frame_and_reports_its_display() {
        let (tx, mut rx) = VideoFrameQueue::channel();
        let packet = |n: usize| WsMessage::Binary(vec![n as u8].into());
        for i in 0..WS_VIDEO_QUEUE {
            assert_eq!(tx.push(1, false, packet(i)), VideoPush::Queued);
        }
        assert_eq!(tx.push(2, true, packet(99)), VideoPush::Dropped(1));
        for i in 1..WS_VIDEO_QUEUE {
            assert_eq!(rx.try_recv(), Ok(packet(i)));
        }
        assert_eq!(rx.try_recv(), Ok(packet(99)));
        drop(rx);
        assert_eq!(tx.push(2, true, packet(100)), VideoPush::Closed);
    }

    #[tokio::test(start_paused = true)]
    async fn dropping_video_sender_wakes_waiting_receiver() {
        let (tx, mut rx) = VideoFrameQueue::channel();
        let waiter = tokio::spawn(async move { rx.recv().await });
        tokio::task::yield_now().await;
        drop(tx);
        let received = tokio::time::timeout(Duration::from_secs(1), waiter)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(received, None);
    }

    #[test]
    fn poisoned_video_queue_still_delivers_frames_and_closes() {
        let (tx, mut rx) = VideoFrameQueue::channel();
        let state = &tx.0.state;
        let panic = std::panic::catch_unwind(|| {
            let _guard = state.lock().expect("new queue");
            panic!("poison video state");
        });
        assert!(panic.is_err());
        assert!(state.is_poisoned());

        let packet = WsMessage::Binary(vec![1].into());
        assert_eq!(tx.push(0, true, packet.clone()), VideoPush::Queued);
        tx.evict_other_displays(0);
        assert_eq!(rx.try_recv(), Ok(packet));
        drop(tx);
        assert_eq!(rx.try_recv(), Err(TryRecvError::Disconnected));
    }

    #[tokio::test(start_paused = true)]
    async fn refresh_retries_per_display_after_full_control_queue_and_repeat_drop() {
        let (tx, mut rx) = mpsc::channel(1);
        let mut recovery = KeyframeRecovery::default();
        let start = Instant::now();
        recovery.on_drop(1, &tx);
        recovery.on_drop(2, &tx); // First request for display 2 hits the full queue.
        assert_eq!(rx.try_recv().unwrap(), encode_misc_refresh_video(Some(1)));
        recovery.on_keyframe(1);
        recovery.retry(&tx).await;
        assert_eq!(Instant::now() - start, KEYFRAME_RETRY_INTERVAL);
        assert_eq!(rx.try_recv().unwrap(), encode_misc_refresh_video(Some(2)));

        recovery.on_keyframe(2);
        tokio::time::advance(Duration::from_millis(500)).await;
        recovery.on_drop(2, &tx);
        assert!(rx.is_empty());
        recovery.on_drop(1, &tx);
        assert_eq!(rx.try_recv().unwrap(), encode_misc_refresh_video(Some(1)));
        recovery.retry(&tx).await;
        assert_eq!(Instant::now() - start, KEYFRAME_RETRY_INTERVAL * 2);
        assert_eq!(rx.try_recv().unwrap(), encode_misc_refresh_video(Some(2)));
        recovery.on_keyframe(2);
        recovery.retry(&tx).await;
        assert_eq!(rx.try_recv().unwrap(), encode_misc_refresh_video(Some(1)));
        recovery.on_keyframe(1);
        assert!(recovery.pending_refresh.is_empty());
    }

    #[test]
    fn adaptive_fps_limits_congestion_steps_and_recovers_only_after_clean_intervals() {
        let mut fps = AdaptiveFpsController::new(30);
        let start = fps.last_change;
        let (tx, mut rx) = mpsc::channel(1);
        for (seconds, expected) in [
            (1, None),
            (2, Some(20)),
            (3, None),
            (4, Some(13)),
            (6, Some(10)),
            (8, None),
            (10, None),
            (12, Some(15)),
            (14, None),
            (16, Some(20)),
            (20, Some(25)),
            (24, Some(30)),
            (28, None),
        ] {
            fps.update(start + Duration::from_secs(seconds), seconds <= 8, &tx);
            assert_eq!(
                rx.try_recv().ok(),
                expected.map(|custom_fps| encode_misc_option(&OptionConfig {
                    custom_fps,
                    ..Default::default()
                })),
                "at {seconds}s"
            );
        }
    }

    #[test]
    fn adaptive_fps_retries_full_queue_without_committing_the_change() {
        let mut fps = AdaptiveFpsController::new(30);
        let start = fps.last_change;
        let at = |seconds| start + Duration::from_secs(seconds);
        let (tx, mut rx) = mpsc::channel(1);
        tx.try_send(vec![]).unwrap();
        fps.update(at(2), true, &tx);
        assert_eq!((fps.current_fps, fps.last_change), (30, start));
        rx.try_recv().unwrap();
        fps.update(at(4), false, &tx);
        assert_eq!((fps.current_fps, fps.last_change), (20, at(4)));

        // The queued reduction fills the channel at the first recovery attempt.
        fps.update(at(8), false, &tx);
        assert_eq!((fps.current_fps, fps.last_change), (20, at(4)));
        rx.try_recv().unwrap();
        fps.update(at(10), false, &tx);
        assert_eq!((fps.current_fps, fps.last_change), (25, at(10)));
        assert_eq!(
            rx.try_recv().unwrap(),
            encode_misc_option(&OptionConfig {
                custom_fps: 25,
                ..Default::default()
            })
        );
    }

    #[tokio::test(start_paused = true)]
    async fn quality_change_resets_fps_and_cooldowns() {
        let mut fps = AdaptiveFpsController::new(30);
        let (tx, _rx) = mpsc::channel(2);
        tokio::time::advance(Duration::from_secs(2)).await;
        fps.update(Instant::now(), true, &tx);
        assert_eq!(fps.current_fps, 20);
        tokio::time::advance(Duration::from_secs(3)).await;
        fps.on_quality_change(60);
        let now = Instant::now();
        assert_eq!((fps.current_fps, fps.base_fps), (60, 60));
        assert_eq!((fps.last_change, fps.last_congestion), (now, now));
        fps.update(now, true, &tx);
        assert_eq!(fps.current_fps, 60);
        fps.update(now + Duration::from_secs(2), true, &tx);
        assert_eq!(fps.current_fps, 40);
    }
}
