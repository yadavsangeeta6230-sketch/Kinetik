use std::{
    mem::size_of,
    time::{Duration, Instant},
};

use kinetikwall_shared::Telemetry;
use windows::{
    Win32::{
        Foundation::FILETIME,
        System::{
            Performance::*,
            ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
            Threading::{GetCurrentProcess, GetProcessTimes},
        },
    },
    core::{PCWSTR, w},
};

pub struct Sampler {
    last: Option<(Instant, u64)>,
    last_sample: Option<Instant>,
    counters: Option<Counters>,
    counters_attempted: bool,
    values: Telemetry,
    render_gpu: Option<f64>,
}

impl Sampler {
    pub fn new() -> Self {
        Self {
            last: None,
            last_sample: None,
            counters: None,
            counters_attempted: false,
            values: Telemetry::default(),
            render_gpu: None,
        }
    }

    /// 3D/render GPU utilization only (excludes VideoDecode/VideoEncode/Copy
    /// so dedicated hardware UHD video decoding never throttles the FPS governor).
    pub fn render_gpu(&self) -> Option<f64> {
        self.render_gpu
    }

    pub fn cached(&self) -> &Telemetry {
        &self.values
    }

    pub fn update(&mut self) -> &Telemetry {
        let now = Instant::now();
        if self
            .last_sample
            .is_some_and(|sample| now.duration_since(sample) < Duration::from_millis(2500))
        {
            return &self.values;
        }
        self.last_sample = Some(now);
        let mut memory = PROCESS_MEMORY_COUNTERS::default();
        let (mut started, mut exited, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        // SAFETY: Buffers are caller-owned; the pseudo-handle is this process.
        unsafe {
            let process = GetCurrentProcess();
            if GetProcessMemoryInfo(
                process,
                &mut memory,
                size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            )
            .is_ok()
            {
                self.values.ram_mb = Some(memory.WorkingSetSize as f64 / 1048576.0);
            }
            if GetProcessTimes(process, &mut started, &mut exited, &mut kernel, &mut user).is_ok() {
                let ticks = |time: FILETIME| {
                    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
                };
                let total = ticks(kernel) + ticks(user);
                let cpus = std::thread::available_parallelism().map_or(1, |v| v.get()) as f64;
                self.values.cpu = self.last.map(|(then, previous)| {
                    total.saturating_sub(previous) as f64
                        / 100000.0
                        / now.duration_since(then).as_secs_f64()
                        / cpus
                });
                self.last = Some((now, total));
            }
        }
        if !self.counters_attempted {
            self.counters_attempted = true;
            self.counters = Counters::new();
        }
        if let Some(counters) = &self.counters {
            let (gpu, render_gpu, vram) = counters.sample();
            self.values.gpu = gpu;
            self.render_gpu = render_gpu;
            self.values.vram_mb = vram;
        }
        &self.values
    }
}

/// Returns true only for 3D/compute/legacy render GPU engines, ignoring
/// dedicated fixed-function VideoDecode, VideoEncode, VideoProcessing, Copy,
/// and Security engines that legitimately spike during UHD video playback.
fn is_render_gpu_engine(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if let Some((_, eng)) = lower.rsplit_once("engtype_") {
        return !matches!(
            eng,
            "videodecode" | "videoencode" | "videoprocessing" | "copy" | "security" | "vr"
        );
    }
    true
}

struct Counters {
    query: PDH_HQUERY,
    gpu: PDH_HCOUNTER,
    vram: PDH_HCOUNTER,
    prefix_utf16: Vec<u16>,
}

impl Counters {
    fn new() -> Option<Self> {
        let mut query = PDH_HQUERY::default();
        // SAFETY: The query and counters stay live until this structure drops.
        unsafe {
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                return None;
            }
            let prefix = format!("pid_{}_", std::process::id());
            let mut counters = Self {
                query,
                gpu: Default::default(),
                vram: Default::default(),
                prefix_utf16: prefix.encode_utf16().collect(),
            };
            let _ = PdhAddEnglishCounterW(
                query,
                w!("\\GPU Engine(*)\\Utilization Percentage"),
                0,
                &mut counters.gpu,
            );
            let _ = PdhAddEnglishCounterW(
                query,
                w!("\\GPU Process Memory(*)\\Dedicated Usage"),
                0,
                &mut counters.vram,
            );
            Some(counters)
        }
    }

    fn sample(&self) -> (Option<f64>, Option<f64>, Option<f64>) {
        // SAFETY: self owns both PDH handles.
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return (None, None, None);
        }
        let engine_samples = self.named_values(self.gpu);
        let gpu = engine_samples
            .as_ref()
            .map(|items| items.iter().map(|(_, v)| *v).fold(0.0, f64::max));
        let render_gpu = engine_samples.as_ref().and_then(|items| {
            let mut found = false;
            let mut peak = 0.0f64;
            for (name, val) in items {
                if is_render_gpu_engine(name) {
                    found = true;
                    peak = peak.max(*val);
                }
            }
            found.then_some(peak)
        });
        let memory = self
            .named_values(self.vram)
            .map(|v| v.iter().map(|(_, val)| *val).sum::<f64>() / 1048576.0);
        (gpu, render_gpu, memory)
    }

    fn named_values(&self, counter: PDH_HCOUNTER) -> Option<Vec<(String, f64)>> {
        let (mut bytes, mut count) = (0, 0);
        // SAFETY: The aligned buffer holds PDH's strings until they are copied.
        unsafe {
            if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, None)
                != PDH_MORE_DATA
            {
                return None;
            }
            let mut storage = vec![0u64; (bytes as usize).div_ceil(size_of::<u64>())];
            let array = storage.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            if PdhGetFormattedCounterArrayW(
                counter,
                PDH_FMT_DOUBLE,
                &mut bytes,
                &mut count,
                Some(array),
            ) != 0
            {
                return None;
            }
            let items = std::slice::from_raw_parts(array, count as usize);
            Some(
                items
                    .iter()
                    .filter_map(|item| {
                        if item.FmtValue.CStatus > 1 || item.szName.is_null() {
                            return None;
                        }
                        let mut ptr = item.szName.0;
                        for &expected in &self.prefix_utf16 {
                            if *ptr != expected {
                                return None;
                            }
                            ptr = ptr.add(1);
                        }
                        let mut len = 0usize;
                        while *item.szName.0.add(len) != 0 {
                            len += 1;
                        }
                        let name = String::from_utf16_lossy(std::slice::from_raw_parts(
                            item.szName.0,
                            len,
                        ));
                        Some((name, item.FmtValue.Anonymous.doubleValue.max(0.0)))
                    })
                    .collect(),
            )
        }
    }
}

impl Drop for Counters {
    fn drop(&mut self) {
        // SAFETY: Closing the query closes its counters.
        let _ = unsafe { PdhCloseQuery(self.query) };
    }
}

#[cfg(test)]
mod tests {
    use super::is_render_gpu_engine;

    #[test]
    fn excludes_fixed_function_video_engines_from_render_load() {
        assert!(is_render_gpu_engine(
            "pid_1234_luid_0x0_phys_0_eng_0_engtype_3D"
        ));
        assert!(is_render_gpu_engine(
            "pid_1234_luid_0x0_phys_0_eng_1_engtype_Compute"
        ));
        assert!(is_render_gpu_engine(
            "pid_1234_luid_0x0_phys_0_eng_2_engtype_LegacyOverlay"
        ));
        assert!(!is_render_gpu_engine(
            "pid_1234_luid_0x0_phys_0_eng_3_engtype_VideoDecode"
        ));
        assert!(!is_render_gpu_engine(
            "pid_1234_luid_0x0_phys_0_eng_4_engtype_VideoEncode"
        ));
        assert!(!is_render_gpu_engine(
            "pid_1234_luid_0x0_phys_0_eng_5_engtype_VideoProcessing"
        ));
        assert!(!is_render_gpu_engine(
            "pid_1234_luid_0x0_phys_0_eng_6_engtype_Copy"
        ));
        assert!(!is_render_gpu_engine(
            "pid_1234_luid_0x0_phys_0_eng_7_engtype_Security"
        ));
    }
}
