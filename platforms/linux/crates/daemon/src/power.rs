use std::{
    fs,
    sync::Mutex,
    time::{Duration, Instant},
};

static CPU_STATE: Mutex<Option<(Instant, u64)>> = Mutex::new(None);

unsafe extern "C" {
    fn nice(inc: i32) -> i32;
}

// Lower priority so foreground apps always win CPU time.
pub fn lower_process_priority() {
    // SAFETY: `nice(10)` only lowers this process's priority.
    unsafe {
        let _ = nice(10);
    }
}

// True only when a battery exists and is discharging.
pub fn is_on_battery() -> bool {
    let Ok(entries) = fs::read_dir("/sys/class/power_supply") else {
        return false;
    };
    let mut saw_battery = false;
    let mut discharging = false;
    for entry in entries.flatten() {
        let base = entry.path();
        let kind = fs::read_to_string(base.join("type")).unwrap_or_default();
        if kind.trim().eq_ignore_ascii_case("Battery") {
            saw_battery = true;
            let status = fs::read_to_string(base.join("status")).unwrap_or_default();
            if status.trim().eq_ignore_ascii_case("Discharging") {
                discharging = true;
            }
        }
    }
    saw_battery && discharging
}

pub fn process_ram_mb() -> Option<f64> {
    let statm = fs::read_to_string("/proc/self/statm").ok()?;
    let rss_pages = statm.split_whitespace().nth(1)?.parse::<f64>().ok()?;
    Some((rss_pages * 4096.0) / (1024.0 * 1024.0))
}

// Samples CPU% from /proc/self/stat at most every 2s.
pub fn process_cpu_percent() -> Option<f64> {
    let now = Instant::now();
    let mut guard = CPU_STATE.lock().ok()?;
    if let Some((prev_at, _)) = *guard
        && now.duration_since(prev_at) < Duration::from_secs(2)
    {
        return None;
    }
    let stat = fs::read_to_string("/proc/self/stat").ok()?;
    let after_comm = stat.rsplit_once(')')?.1;
    let fields: Vec<&str> = after_comm.split_whitespace().collect();
    // Fields after ')' start at index 0 = state (field 3), so utime = 11, stime = 12.
    let utime = fields.get(11)?.parse::<u64>().ok()?;
    let stime = fields.get(12)?.parse::<u64>().ok()?;
    let total_ticks = utime.saturating_add(stime);
    let result = guard.and_then(|(prev_at, prev_ticks)| {
        let elapsed = now.duration_since(prev_at).as_secs_f64();
        if elapsed <= 0.1 {
            return None;
        }
        let cpus = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
        // Standard Linux USER_HZ is 100 ticks/sec.
        let cpu_secs = total_ticks.saturating_sub(prev_ticks) as f64 / 100.0;
        Some(((cpu_secs / elapsed) / cpus * 100.0).clamp(0.0, 100.0))
    });
    *guard = Some((now, total_ticks));
    result
}

// Steps FPS down under sustained frame pressure so low-end GPUs stay cool.
pub struct FrameGovernor {
    scale: f32,
    last_adjust: Instant,
    slow_streak: u32,
    fast_streak: u32,
}

impl Default for FrameGovernor {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameGovernor {
    pub fn new() -> Self {
        Self {
            scale: 1.0,
            last_adjust: Instant::now(),
            slow_streak: 0,
            fast_streak: 0,
        }
    }

    pub fn effective_fps(&self, base_fps: u32) -> u32 {
        ((base_fps as f32 * self.scale).round() as u32).clamp(10, base_fps.max(10))
    }

    pub fn feed(&mut self, frame_cost: Duration, frame_budget: Duration) {
        if frame_cost > frame_budget.mul_f32(1.4) {
            self.slow_streak = self.slow_streak.saturating_add(1);
            self.fast_streak = 0;
        } else if frame_cost < frame_budget.mul_f32(0.55) {
            self.fast_streak = self.fast_streak.saturating_add(1);
            self.slow_streak = 0;
        } else {
            self.slow_streak = 0;
            self.fast_streak = 0;
        }
        if self.last_adjust.elapsed() < Duration::from_secs(2) {
            return;
        }
        if self.slow_streak >= 6 && self.scale > 0.34 {
            self.scale = (self.scale * 0.5).max(0.34);
            self.slow_streak = 0;
            self.last_adjust = Instant::now();
        } else if self.fast_streak >= 20 && self.scale < 1.0 {
            self.scale = (self.scale * 2.0).min(1.0);
            self.fast_streak = 0;
            self.last_adjust = Instant::now();
        }
    }
}
