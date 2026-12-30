//! NyawitDroid audio subsystem (Fase 6): `AudioManager`, `AudioTrack`, and a
//! portable stereo PCM mixer with pluggable `AudioBackend` (ready for `cpal`
//! on desktop OSes and headless capture in CI).

use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamType {
    VoiceCall,
    System,
    Ring,
    Music,
    Alarm,
    Notification,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackState {
    Stopped,
    Playing,
    Paused,
}

#[derive(Debug, Clone)]
pub struct AudioConfig {
    pub sample_rate: u32,
    pub channels: u16,
    pub buffer_frames: usize,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            sample_rate: 48_000,
            channels: 2,
            buffer_frames: 1024,
        }
    }
}

/// Sink trait allowing `cpal` (per-OS) or a headless test buffer to consume
/// mixed stereo f32 frames.
pub trait AudioBackend {
    fn submit(&mut self, samples: &[f32]);
}

#[derive(Debug, Default)]
pub struct CaptureBackend {
    pub samples: Vec<f32>,
}

impl AudioBackend for CaptureBackend {
    fn submit(&mut self, samples: &[f32]) {
        self.samples.extend_from_slice(samples);
    }
}

#[derive(Debug)]
pub struct AudioTrack {
    pub id: u32,
    pub stream_type: StreamType,
    pub config: AudioConfig,
    pub state: TrackState,
    pub volume: f32,
    queue: VecDeque<f32>,
    underruns: u64,
}

impl AudioTrack {
    pub fn new(id: u32, stream_type: StreamType, config: AudioConfig) -> Self {
        Self {
            id,
            stream_type,
            config,
            state: TrackState::Stopped,
            volume: 1.0,
            queue: VecDeque::new(),
            underruns: 0,
        }
    }

    pub fn play(&mut self) {
        self.state = TrackState::Playing;
    }

    pub fn pause(&mut self) {
        if self.state == TrackState::Playing {
            self.state = TrackState::Paused;
        }
    }

    pub fn stop(&mut self) {
        self.state = TrackState::Stopped;
        self.queue.clear();
    }

    pub fn flush(&mut self) {
        self.queue.clear();
    }

    pub fn set_volume(&mut self, v: f32) {
        self.volume = v.clamp(0.0, 1.0);
    }

    pub fn write_f32(&mut self, samples: &[f32]) -> usize {
        for &s in samples {
            self.queue.push_back(s.clamp(-1.0, 1.0));
        }
        samples.len()
    }

    pub fn write_i16(&mut self, samples: &[i16]) -> usize {
        for &s in samples {
            self.queue.push_back((s as f32 / 32768.0).clamp(-1.0, 1.0));
        }
        samples.len()
    }

    pub fn buffered_samples(&self) -> usize {
        self.queue.len()
    }

    pub fn underruns(&self) -> u64 {
        self.underruns
    }

    fn pull_stereo_sample(&mut self, master_gain: f32) -> (f32, f32) {
        if self.state != TrackState::Playing {
            return (0.0, 0.0);
        }
        let gain = self.volume * master_gain;
        if self.config.channels == 1 {
            match self.queue.pop_front() {
                Some(m) => (m * gain, m * gain),
                None => {
                    self.underruns += 1;
                    (0.0, 0.0)
                }
            }
        } else {
            let l = self.queue.pop_front();
            let r = self.queue.pop_front();
            match (l, r) {
                (Some(lv), Some(rv)) => (lv * gain, rv * gain),
                _ => {
                    self.underruns += 1;
                    (0.0, 0.0)
                }
            }
        }
    }
}

#[derive(Debug)]
pub struct AudioManager {
    next_id: u32,
    pub master_volume: f32,
    pub muted: bool,
    pub tracks: Vec<AudioTrack>,
}

impl Default for AudioManager {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioManager {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            master_volume: 1.0,
            muted: false,
            tracks: Vec::new(),
        }
    }

    pub fn create_track(&mut self, stream_type: StreamType, config: AudioConfig) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        self.tracks.push(AudioTrack::new(id, stream_type, config));
        id
    }

    pub fn track_mut(&mut self, id: u32) -> Option<&mut AudioTrack> {
        self.tracks.iter_mut().find(|t| t.id == id)
    }

    pub fn remove_track(&mut self, id: u32) {
        self.tracks.retain(|t| t.id != id);
    }

    pub fn set_master_volume(&mut self, v: f32) {
        self.master_volume = v.clamp(0.0, 1.0);
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }

    /// Mix `frames` stereo samples from all playing tracks and push to `backend`.
    pub fn mix_frames(&mut self, frames: usize, backend: &mut dyn AudioBackend) -> Vec<f32> {
        let gain = if self.muted { 0.0 } else { self.master_volume };
        let mut out = Vec::with_capacity(frames * 2);
        for _ in 0..frames {
            let mut l = 0.0f32;
            let mut r = 0.0f32;
            for track in &mut self.tracks {
                let (tl, tr) = track.pull_stereo_sample(gain);
                l += tl;
                r += tr;
            }
            out.push(l.clamp(-1.0, 1.0));
            out.push(r.clamp(-1.0, 1.0));
        }
        backend.submit(&out);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixes_multiple_tracks_with_volume_and_clamping() {
        let mut mgr = AudioManager::new();
        let t1 = mgr.create_track(StreamType::Music, AudioConfig::default());
        let t2 = mgr.create_track(
            StreamType::Notification,
            AudioConfig {
                channels: 1,
                ..Default::default()
            },
        );
        {
            let tr = mgr.track_mut(t1).unwrap();
            tr.set_volume(0.5);
            tr.write_f32(&[0.8, -0.4, 1.0, 1.0]);
            tr.play();
        }
        {
            let tr = mgr.track_mut(t2).unwrap();
            tr.write_i16(&[16384, -16384]);
            tr.play();
        }
        let mut sink = CaptureBackend::default();
        let mixed = mgr.mix_frames(2, &mut sink);
        assert_eq!(mixed.len(), 4);
        assert!((mixed[0] - 0.9).abs() < 1e-3);
        assert!((mixed[1] - 0.3).abs() < 1e-3);
        assert!((mixed[2] - 0.0).abs() < 1e-3);
        assert_eq!(sink.samples, mixed);
    }

    #[test]
    fn mute_pause_and_stop_semantics() {
        let mut mgr = AudioManager::new();
        let t = mgr.create_track(StreamType::Music, AudioConfig::default());
        let tr = mgr.track_mut(t).unwrap();
        tr.write_f32(&[0.5, 0.5, 0.5, 0.5]);
        tr.play();
        mgr.set_muted(true);
        let mut sink = CaptureBackend::default();
        let out = mgr.mix_frames(1, &mut sink);
        assert_eq!(out, [0.0, 0.0]);
        mgr.track_mut(t).unwrap().pause();
        assert_eq!(mgr.track_mut(t).unwrap().state, TrackState::Paused);
        mgr.track_mut(t).unwrap().stop();
        assert_eq!(mgr.track_mut(t).unwrap().buffered_samples(), 0);
    }
}
