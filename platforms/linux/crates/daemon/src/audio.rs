use std::{
    io::Read,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread,
    time::Duration,
};

use m7wall_linux_shared::append_log;
use rustfft::{FftPlanner, num_complex::Complex};

const SAMPLE_RATE: f32 = 48_000.0;
const FFT_SIZE: usize = 512;

#[derive(Clone)]
pub struct AudioLevels {
    bits: Arc<[AtomicU32; 4]>,
    enabled: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

impl Default for AudioLevels {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioLevels {
    pub fn new() -> Self {
        Self {
            bits: Arc::new([
                AtomicU32::new(0),
                AtomicU32::new(0),
                AtomicU32::new(0),
                AtomicU32::new(0),
            ]),
            enabled: Arc::new(AtomicBool::new(false)),
            stop: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::Release);
        if !on {
            self.write([0.0; 4]);
        }
    }

    pub fn read(&self) -> [f32; 4] {
        [
            f32::from_bits(self.bits[0].load(Ordering::Acquire)),
            f32::from_bits(self.bits[1].load(Ordering::Acquire)),
            f32::from_bits(self.bits[2].load(Ordering::Acquire)),
            f32::from_bits(self.bits[3].load(Ordering::Acquire)),
        ]
    }

    fn write(&self, levels: [f32; 4]) {
        for (slot, val) in self.bits.iter().zip(levels) {
            let safe = if val.is_finite() {
                val.clamp(0.0, 1.0)
            } else {
                0.0
            };
            slot.store(safe.to_bits(), Ordering::Release);
        }
    }

    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::Release);
    }

    /// Starts a lightweight background PipeWire/PulseAudio monitor capture thread.
    /// Automatically sleeps with 0% CPU when audio reactivity is disabled.
    pub fn start_worker(&self) {
        let levels = self.clone();
        let _ = thread::Builder::new()
            .name("m7wall-audio".into())
            .spawn(move || {
                let mut planner = FftPlanner::<f32>::new();
                let fft = planner.plan_fft_forward(FFT_SIZE);
                let mut buf = vec![0u8; FFT_SIZE * 4];
                let mut spectrum = vec![Complex::new(0.0, 0.0); FFT_SIZE];
                let mut scratch = vec![Complex::new(0.0, 0.0); fft.get_inplace_scratch_len()];
                let hann: Vec<f32> = (0..FFT_SIZE)
                    .map(|i| {
                        let phase = 2.0 * std::f32::consts::PI * i as f32 / FFT_SIZE as f32;
                        0.5 * (1.0 - phase.cos())
                    })
                    .collect();
                let mut smooth = [0.0f32; 4];
                let mut missing_logged = false;
                let mut backoff = Duration::from_millis(500);

                while !levels.stop.load(Ordering::Acquire) {
                    if !levels.enabled.load(Ordering::Acquire) {
                        smooth = [0.0; 4];
                        levels.write(smooth);
                        backoff = Duration::from_millis(500);
                        thread::sleep(Duration::from_millis(250));
                        continue;
                    }
                    let mut child = match spawn_monitor_capture() {
                        Some(child) => {
                            missing_logged = false;
                            backoff = Duration::from_millis(500);
                            child
                        }
                        None => {
                            if !missing_logged {
                                missing_logged = true;
                                append_log(
                                    "daemon.log",
                                    "WARN",
                                    "Neither parec nor pw-record found; audio reactivity idle",
                                );
                            }
                            thread::sleep(backoff);
                            backoff = (backoff * 2).min(Duration::from_secs(10));
                            continue;
                        }
                    };
                    if let Some(mut stdout) = child.stdout.take() {
                        while levels.enabled.load(Ordering::Acquire)
                            && !levels.stop.load(Ordering::Acquire)
                        {
                            if stdout.read_exact(&mut buf).is_err() {
                                break;
                            }
                            let bins =
                                compute_bands(&buf, &fft, &mut spectrum, &mut scratch, &hann);
                            for (dst, src) in smooth.iter_mut().zip(bins) {
                                *dst = if src > *dst {
                                    *dst * 0.45 + src * 0.55
                                } else {
                                    *dst * 0.85 + src * 0.15
                                };
                            }
                            levels.write(smooth);
                        }
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    smooth = [0.0; 4];
                    levels.write(smooth);
                    thread::sleep(Duration::from_millis(500));
                }
            });
    }
}

fn spawn_monitor_capture() -> Option<std::process::Child> {
    if let Ok(child) = Command::new("parec")
        .args([
            "--device=@DEFAULT_MONITOR@",
            "--raw",
            "--format=float32le",
            "--rate=48000",
            "--channels=1",
            "--latency-msec=25",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        return Some(child);
    }
    Command::new("pw-record")
        .args([
            "--raw",
            "--format=f32",
            "--rate=48000",
            "--channels=1",
            "--properties",
            "stream.capture.sink=true",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

fn compute_bands(
    pcm_le: &[u8],
    fft: &Arc<dyn rustfft::Fft<f32>>,
    spectrum: &mut [Complex<f32>],
    scratch: &mut [Complex<f32>],
    hann: &[f32],
) -> [f32; 4] {
    for (i, chunk) in pcm_le.chunks_exact(4).take(FFT_SIZE).enumerate() {
        let sample = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        let clean = if sample.is_finite() { sample } else { 0.0 };
        spectrum[i] = Complex::new(clean * hann[i], 0.0);
    }
    fft.process_with_scratch(spectrum, scratch);

    let bin_hz = SAMPLE_RATE / FFT_SIZE as f32;
    let avg_range = |lo_hz: f32, hi_hz: f32| -> f32 {
        // Start at bin >= 1 so DC offset never contaminates the bass band.
        let lo = (lo_hz / bin_hz).floor().max(1.0) as usize;
        let hi = ((hi_hz / bin_hz).ceil() as usize)
            .max(lo + 1)
            .min(FFT_SIZE / 2);
        let mut sum = 0.0f32;
        for bin in &spectrum[lo..hi] {
            sum += bin.norm();
        }
        ((sum / (hi - lo) as f32) / 14.0).clamp(0.0, 1.0)
    };

    let bass = avg_range(20.0, 180.0);
    let mid = avg_range(180.0, 1_500.0);
    let treble = avg_range(1_500.0, 10_000.0);
    let overall = (bass * 0.5 + mid * 0.35 + treble * 0.15).clamp(0.0, 1.0);
    [bass, mid, treble, overall]
}
