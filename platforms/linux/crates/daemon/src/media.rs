use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use m7wall_linux_shared::{append_log, config_dir};

const MIN_PROXY_BYTES: u64 = 4 * 1024;
const MAX_PROXY_BYTES_SOURCE_TRIGGER: u64 = 40 * 1024 * 1024;

pub struct VideoMetadata {
    pub width: u32,
    pub height: u32,
    pub fps: Option<f32>,
}

/// Probes video dimensions and frame rate via `ffprobe` without bundling FFmpeg.
pub fn probe_video(path: &Path) -> Result<VideoMetadata> {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height,r_frame_rate",
            "-of",
            "default=noprint_wrappers=1:nokey=1",
        ])
        .arg(path)
        .output()
        .context("ffprobe is required to import videos (install ffmpeg package)")?;
    if !output.status.success() {
        bail!("Could not inspect video file");
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut lines = text.lines();
    let width = lines
        .next()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .filter(|&w| w > 0)
        .context("Video width is unavailable")?;
    let height = lines
        .next()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .filter(|&h| h > 0)
        .context("Video height is unavailable")?;
    let fps = lines.next().and_then(parse_rate);
    Ok(VideoMetadata { width, height, fps })
}

fn parse_rate(raw: &str) -> Option<f32> {
    let (num, den) = raw.trim().split_once('/')?;
    let n = num.parse::<f32>().ok()?;
    let d = den.parse::<f32>().ok()?;
    (d > 0.0 && n > 0.0).then_some(n / d)
}

pub fn extract_thumbnail(path: &Path, output: &Path) -> Result<()> {
    let status = Command::new("ffmpeg")
        .args(["-y", "-v", "error", "-ss", "0.5", "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-vf", "scale='min(480,iw)':-2"])
        .arg(output)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .context("ffmpeg is required to extract video thumbnails")?;
    if !status.success() {
        bail!("Could not extract thumbnail frame from video");
    }
    Ok(())
}

pub fn proxies_dir() -> Result<PathBuf> {
    Ok(config_dir()?.join("proxies"))
}

pub fn proxy_path_for(id: &str) -> Result<PathBuf> {
    Ok(proxies_dir()?.join(format!("{id}.mp4")))
}

/// Returns true when a source video benefits from a lightweight cached H.264 proxy.
pub fn needs_proxy(path: &Path, width: u32, height: u32) -> bool {
    if width > 1920 || height > 1080 {
        return true;
    }
    fs::metadata(path).is_ok_and(|m| m.len() > MAX_PROXY_BYTES_SOURCE_TRIGGER)
}

pub fn resolve_playback_path(id: &str, source: &Path) -> PathBuf {
    if let Ok(cache) = proxy_path_for(id)
        && fs::metadata(&cache).is_ok_and(|m| m.is_file() && m.len() > MIN_PROXY_BYTES)
    {
        return cache;
    }
    source.to_path_buf()
}

pub fn remove_proxy_cache(id: &str) {
    if let Ok(cache) = proxy_path_for(id) {
        let _ = fs::remove_file(cache);
    }
}

// Builds a display-sized H.264 proxy atomically so 4K video stays light.
pub fn build_proxy(id: &str, source: &Path, target_w: u32, target_h: u32) -> Result<PathBuf> {
    let dir = proxies_dir()?;
    fs::create_dir_all(&dir)?;
    let dest = dir.join(format!("{id}.mp4"));
    if fs::metadata(&dest).is_ok_and(|m| m.is_file() && m.len() > MIN_PROXY_BYTES) {
        return Ok(dest);
    }
    let tmp = dir.join(format!("{id}.partial-{}.mp4", std::process::id()));
    let w = target_w.clamp(640, 1920) & !1;
    let h = target_h.clamp(360, 1080) & !1;
    let vf = format!(
        "scale='min({w},iw)':'min({h},ih)':force_original_aspect_ratio=decrease,\
         scale=trunc(iw/2)*2:trunc(ih/2)*2,format=yuv420p"
    );
    let status = Command::new("ffmpeg")
        .args(["-y", "-v", "error", "-threads", "2", "-i"])
        .arg(source)
        .args([
            "-an",
            "-vf",
            &vf,
            "-r",
            "30",
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            "23",
            "-movflags",
            "+faststart",
        ])
        .arg(&tmp)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .context("ffmpeg proxy encode launch failed")?;
    if !status.success() {
        let _ = fs::remove_file(&tmp);
        bail!("ffmpeg proxy encode exited with {status}");
    }
    if !fs::metadata(&tmp).is_ok_and(|m| m.len() > MIN_PROXY_BYTES) {
        let _ = fs::remove_file(&tmp);
        bail!("Generated proxy file was empty");
    }
    // Probe one valid video stream before promoting the proxy.
    if probe_video(&tmp).is_err() {
        let _ = fs::remove_file(&tmp);
        bail!("Generated proxy failed validation probe");
    }
    fs::rename(&tmp, &dest)?;
    Ok(dest)
}

pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

struct FramePool {
    ready: Option<Vec<u8>>,
    spare: Option<Vec<u8>>,
}

// Streams RGBA frames from ffmpeg (-hwaccel auto, software fallback) using a swap pool.
pub struct VideoDecoder {
    pool: Arc<Mutex<FramePool>>,
    width: u32,
    height: u32,
    stop: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
}

impl VideoDecoder {
    pub fn start(path: PathBuf, width: u32, height: u32, fps: u32) -> Self {
        let w = width.clamp(160, 1920) & !1;
        let h = height.clamp(90, 1080) & !1;
        let safe_fps = fps.clamp(10, 60);
        let frame_bytes = (w as usize).saturating_mul(h as usize).saturating_mul(4);
        let pool = Arc::new(Mutex::new(FramePool {
            ready: None,
            spare: Some(vec![0u8; frame_bytes]),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let child_slot: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));

        let t_pool = pool.clone();
        let t_stop = stop.clone();
        let t_child = child_slot.clone();
        let _ = thread::Builder::new()
            .name("m7wall-video".into())
            .spawn(move || {
                let mut write_buf = vec![0u8; frame_bytes];
                let mut use_hwaccel = true;
                let mut logged_spawn_err = false;
                let mut backoff = Duration::from_millis(250);

                while !t_stop.load(Ordering::Acquire) {
                    let mut cmd = Command::new("ffmpeg");
                    cmd.args(["-v", "error", "-stream_loop", "-1"]);
                    if use_hwaccel {
                        cmd.args(["-hwaccel", "auto"]);
                    }
                    // Preserve aspect ratio with letterbox padding inside (w x h) so Fill/Fit/Stretch
                    // are controlled accurately by `renderer::compute_geometry()` instead of pre-cropping.
                    let vf = format!(
                        "fps={safe_fps},scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2"
                    );
                    cmd.arg("-i")
                        .arg(&path)
                        .args(["-an", "-vf", &vf, "-f", "rawvideo", "-pix_fmt", "rgba", "-"])
                        .stdin(Stdio::null())
                        .stdout(Stdio::piped())
                        .stderr(Stdio::null());

                    let mut child = match cmd.spawn() {
                        Ok(c) => {
                            logged_spawn_err = false;
                            c
                        }
                        Err(err) => {
                            if !logged_spawn_err {
                                logged_spawn_err = true;
                                let msg = format!("ffmpeg spawn failed: {err}");
                                append_log("daemon.log", "ERROR", &msg);
                            }
                            thread::sleep(backoff);
                            backoff = (backoff * 2).min(Duration::from_secs(5));
                            continue;
                        }
                    };
                    let stdout = child.stdout.take();
                    if let Ok(mut guard) = t_child.lock() {
                        *guard = Some(child);
                    }
                    let mut read_any = false;
                    if let Some(mut reader) = stdout {
                        while !t_stop.load(Ordering::Acquire) {
                            if reader.read_exact(&mut write_buf).is_err() {
                                break;
                            }
                            read_any = true;
                            backoff = Duration::from_millis(250);
                            if let Ok(mut slot) = t_pool.lock() {
                                let prev = slot.ready.replace(write_buf);
                                write_buf = prev
                                    .or_else(|| slot.spare.take())
                                    .filter(|b| b.len() == frame_bytes)
                                    .unwrap_or_else(|| vec![0u8; frame_bytes]);
                            }
                        }
                    }
                    if let Ok(mut guard) = t_child.lock()
                        && let Some(mut c) = guard.take()
                    {
                        let _ = c.kill();
                        let _ = c.wait();
                    }
                    if !read_any && use_hwaccel {
                        use_hwaccel = false;
                        append_log(
                            "daemon.log",
                            "WARN",
                            "Hardware video decode failed; retrying in software mode",
                        );
                    } else if !t_stop.load(Ordering::Acquire) {
                        thread::sleep(backoff);
                        backoff = (backoff * 2).min(Duration::from_secs(4));
                    }
                }
            });

        Self {
            pool,
            width: w,
            height: h,
            stop,
            child: child_slot,
        }
    }

    /// Takes the latest decoded frame without allocating; caller returns the buffer via
    /// `recycle_frame()` right after GPU upload.
    pub fn take_frame(&self) -> Option<VideoFrame> {
        let mut guard = self.pool.lock().ok()?;
        let rgba = guard.ready.take()?;
        Some(VideoFrame {
            width: self.width,
            height: self.height,
            rgba,
        })
    }

    pub fn recycle_frame(&self, buf: Vec<u8>) {
        if let Ok(mut guard) = self.pool.lock() {
            if guard.spare.is_none() {
                guard.spare = Some(buf);
            }
        }
    }
}

impl Drop for VideoDecoder {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Ok(mut guard) = self.child.lock()
            && let Some(mut c) = guard.take()
        {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}
