//! Optional neutral measurements, never settlement authority.
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};
pub const MAX_AGE_MS: u64 = 2_000;
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis().min(u64::MAX as u128) as u64)
}
/// The fraction describes the primary stream's bytes, or measured output media time.
/// Later transport and processing phases intentionally carry no numeric progress.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum TransferPhase {
    #[default]
    Primary,
    Clip,
    Transcoding,
    ClipTranscoding,
    TranscodeRecovery,
    Audio,
    Processing,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct TransferProgress {
    pub downloaded_bytes: u64,
    pub exact_total_bytes: Option<u64>,
    #[serde(default)]
    pub estimated_total_bytes: Option<u64>,
    #[serde(default)]
    pub phase: TransferPhase,
    pub bytes_per_second: Option<f64>,
    /// FFmpeg media seconds per wall second; never network throughput.
    #[serde(default)]
    pub media_speed: Option<f64>,
    pub fraction: Option<f32>,
    pub observed_at_ms: u64,
    pub merging: bool,
}
impl TransferProgress {
    pub fn recent(&self, now: u64) -> bool {
        now >= self.observed_at_ms && now - self.observed_at_ms < MAX_AGE_MS
    }
    pub fn speed_at(&self, now: u64) -> Option<f64> {
        self.bytes_per_second
            .filter(|speed| matches!(self.phase, TransferPhase::Primary | TransferPhase::Audio | TransferPhase::Processing) && !self.merging && self.recent(now) && speed.is_finite() && *speed >= 0.)
    }
    pub fn media_speed_at(&self, now: u64) -> Option<f64> {
        self.media_speed.filter(|speed| matches!(self.phase, TransferPhase::Clip | TransferPhase::ClipTranscoding | TransferPhase::Transcoding) && !self.merging
            && self.recent(now) && speed.is_finite() && *speed >= 0.)
    }
    pub fn fraction_at(&self, now: u64) -> Option<f32> {
        self.fraction.filter(|fraction| {
            !self.merging
                && matches!(self.phase, TransferPhase::Primary | TransferPhase::Clip | TransferPhase::ClipTranscoding | TransferPhase::Transcoding)
                && self.recent(now)
                && fraction.is_finite()
                && (0. ..=1.).contains(fraction)
        })
    }
}
