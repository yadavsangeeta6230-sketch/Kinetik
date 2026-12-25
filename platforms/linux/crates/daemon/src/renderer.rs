use std::{borrow::Cow, fs, path::Path};

use anyhow::{Context, Result, bail};
use bytemuck::{Pod, Zeroable};
use m7wall_linux_shared::{Kind, Scaling, Wallpaper, append_log};
use raw_window_handle::{RawDisplayHandle, RawWindowHandle};

use crate::arena::ArenaUniforms;

pub const SHADER_RONIN: &str = include_str!("../../../shaders/ronin_storm.wgsl");
pub const SHADER_VOID: &str = include_str!("../../../shaders/void_singularity.wgsl");
pub const SHADER_KOI: &str = include_str!("../../../shaders/koi_eclipse.wgsl");

const FULLSCREEN_VERTEX_WGSL: &str = r#"
struct VertexOut {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
}

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VertexOut {
    let x = f32((idx << 1u) & 2u);
    let y = f32(idx & 2u);
    var out: VertexOut;
    out.pos = vec4f(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
    out.uv = vec2f(x, y);
    return out;
}
"#;

const VIDEO_WGSL: &str = r#"
struct WallpaperUniforms {
    viewport: vec4f,
    tint: vec4f,
    audio: vec4f,
    geometry: vec4f,
    mouse: vec4f,
}

@group(0) @binding(0) var<uniform> m7: WallpaperUniforms;
@group(0) @binding(1) var frame_tex: texture_2d<f32>;
@group(0) @binding(2) var frame_samp: sampler;

@fragment
fn fs_main(@location(0) uv: vec2f) -> @location(0) vec4f {
    let p = (uv - 0.5) * m7.geometry.xy + 0.5;
    if any(p < vec2f(0.0)) || any(p > vec2f(1.0)) {
        return vec4f(0.0, 0.0, 0.0, 1.0);
    }
    let sample_uv = vec2f(p.x, 1.0 - p.y);
    let rgb = textureSample(frame_tex, frame_samp, sample_uv).rgb * m7.tint.rgb;
    return vec4f(rgb, 1.0);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct WallpaperUniforms {
    pub viewport: [f32; 4], // xy = pixels, z = seconds, w = aspect
    pub tint: [f32; 4],     // rgb = tint 0..1
    pub audio: [f32; 4],    // bass, low-mid, high-mid, overall
    pub geometry: [f32; 4], // canvas scale for Fill/Fit/Stretch
    pub mouse: [f32; 4],    // xy = uv, z = pressed, w = inside
}

impl Default for WallpaperUniforms {
    fn default() -> Self {
        Self {
            viewport: [1920.0, 1080.0, 0.0, 16.0 / 9.0],
            tint: [1.0, 1.0, 1.0, 1.0],
            audio: [0.0; 4],
            geometry: [1.0, 1.0, 0.0, 0.0],
            mouse: [0.5, 0.5, 0.0, 0.0],
        }
    }
}

pub fn compute_geometry(
    view_w: u32,
    view_h: u32,
    media_w: u32,
    media_h: u32,
    scaling: Scaling,
) -> [f32; 4] {
    let vw = view_w.max(1) as f32;
    let vh = view_h.max(1) as f32;
    let mw = media_w.max(1) as f32;
    let mh = media_h.max(1) as f32;
    let view_aspect = vw / vh;
    let media_aspect = mw / mh;
    match scaling {
        Scaling::Stretch | Scaling::Span => [1.0, 1.0, 0.0, 0.0],
        Scaling::Fill => {
            if view_aspect > media_aspect {
                [1.0, media_aspect / view_aspect, 0.0, 0.0]
            } else {
                [view_aspect / media_aspect, 1.0, 0.0, 0.0]
            }
        }
        Scaling::Fit => {
            if view_aspect > media_aspect {
                [view_aspect / media_aspect, 1.0, 0.0, 0.0]
            } else {
                [1.0, media_aspect / view_aspect, 0.0, 0.0]
            }
        }
    }
}

pub struct GpuContext {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub vendor: String,
    pub backend: String,
    pub lite: bool,
}

impl GpuContext {
    pub fn init() -> Result<Self> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::VULKAN | wgpu::Backends::GL,
            ..Default::default()
        });
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .or_else(|| {
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: None,
                force_fallback_adapter: true,
            }))
        })
        .context("No Vulkan or OpenGL ES adapter available")?;

        let info = adapter.get_info();
        let vendor = info.name.clone();
        let backend = format!("{:?}", info.backend);
        let lite = !matches!(info.device_type, wgpu::DeviceType::DiscreteGpu);
        append_log(
            "daemon.log",
            "INFO",
            &format!(
                "Selected GPU adapter='{vendor}' backend={backend} type={:?} lite={lite}",
                info.device_type
            ),
        );
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("m7wall-device"),
                required_features: wgpu::Features::empty(),
                required_limits:
                    wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::MemoryUsage,
            },
            None,
        ))
        .context("Failed to create GPU device")?;

        let dev_err_logged = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = dev_err_logged.clone();
        device.on_uncaptured_error(Box::new(move |err| {
            if !flag.swap(true, std::sync::atomic::Ordering::Relaxed) {
                append_log("daemon.log", "ERROR", &format!("wgpu error: {err}"));
            }
        }));

        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            vendor,
            backend,
            lite,
        })
    }
}

pub struct SurfaceRenderer {
    pub display_id: String,
    pub width: u32,
    pub height: u32,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    uniform_buf: wgpu::Buffer,
    arena_buf: wgpu::Buffer,
    shader_bgl: wgpu::BindGroupLayout,
    shader_bg: wgpu::BindGroup,
    ronin_bgl: wgpu::BindGroupLayout,
    ronin_bg: wgpu::BindGroup,
    video_bgl: wgpu::BindGroupLayout,
    video_bg: wgpu::BindGroup,
    video_tex: wgpu::Texture,
    video_tex_format: wgpu::TextureFormat,
    video_tex_size: (u32, u32),
    sampler: wgpu::Sampler,
    vert_module: wgpu::ShaderModule,
    shader_pipeline: wgpu::RenderPipeline,
    video_pipeline: wgpu::RenderPipeline,
    active_key: String,
    is_video: bool,
    is_ronin: bool,
    pub last_shader_error: Option<String>,
}

impl SurfaceRenderer {
    /// # Safety
    /// The OS display and window handles must stay alive for the lifetime of `SurfaceRenderer`.
    pub unsafe fn new(
        gpu: &GpuContext,
        display_id: String,
        raw_display_handle: RawDisplayHandle,
        raw_window_handle: RawWindowHandle,
        width: u32,
        height: u32,
    ) -> Result<Self> {
        let surface = unsafe {
            gpu.instance
                .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                    raw_display_handle,
                    raw_window_handle,
                })
        }
        .context("Create wgpu surface for display")?;

        let caps = surface.get_capabilities(&gpu.adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .or_else(|| caps.formats.first().copied())
            .context("Surface reports no supported texture formats")?;
        let alpha_mode = if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::Opaque) {
            wgpu::CompositeAlphaMode::Opaque
        } else {
            caps.alpha_modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Opaque)
        };

        let w = width.max(1);
        let h = height.max(1);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: w,
            height: h,
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode,
            view_formats: Vec::new(),
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&gpu.device, &config);

        let uniform_buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("m7wall-uniforms"),
            size: std::mem::size_of::<WallpaperUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let arena_buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("m7wall-arena-uniforms"),
            size: std::mem::size_of::<ArenaUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let shader_bgl = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("m7wall-shader-bgl"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });
        let shader_bg = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("m7wall-shader-bg"),
            layout: &shader_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });

        let ronin_bgl = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("m7wall-ronin-bgl"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            });
        let ronin_bg = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("m7wall-ronin-bg"),
            layout: &ronin_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: arena_buf.as_entire_binding(),
                },
            ],
        });

        let sampler = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("m7wall-video-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let video_bgl = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("m7wall-video-bgl"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });
        let video_tex_format = if format.is_srgb() {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };
        let (video_tex, video_bg) = create_video_texture_and_bg(
            &gpu.device,
            &video_bgl,
            &uniform_buf,
            &sampler,
            16,
            16,
            video_tex_format,
        );

        let vert_module = gpu
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("m7wall-fullscreen-vert"),
                source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(FULLSCREEN_VERTEX_WGSL)),
            });

        let shader_pipeline = build_shader_pipeline(
            &gpu.device,
            format,
            &ronin_bgl,
            &vert_module,
            wgpu::ShaderSource::Wgsl(Cow::Borrowed(SHADER_RONIN)),
        )?;
        let video_pipeline = build_video_pipeline(&gpu.device, format, &video_bgl, &vert_module);

        Ok(Self {
            display_id,
            width: w,
            height: h,
            surface,
            config,
            uniform_buf,
            arena_buf,
            shader_bgl,
            shader_bg,
            ronin_bgl,
            ronin_bg,
            video_bgl,
            video_bg,
            video_tex,
            video_tex_format,
            video_tex_size: (16, 16),
            sampler,
            vert_module,
            shader_pipeline,
            video_pipeline,
            active_key: "builtin:ronin_storm".to_owned(),
            is_video: false,
            is_ronin: true,
            last_shader_error: None,
        })
    }

    pub fn resize(&mut self, gpu: &GpuContext, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if w == self.width && h == self.height {
            return;
        }
        self.width = w;
        self.height = h;
        self.config.width = w;
        self.config.height = h;
        self.surface.configure(&gpu.device, &self.config);
    }

    pub fn set_wallpaper(&mut self, gpu: &GpuContext, wallpaper: &Wallpaper) {
        if wallpaper.kind.video() {
            // Keep the previous shader/frame until the first decoded frame arrives,
            // so a slow video open never shows an uninitialized texture.
            self.active_key = format!("video:{}", wallpaper.id);
            self.last_shader_error = None;
            return;
        }
        let key = match wallpaper.kind {
            Kind::Builtin => format!(
                "builtin:{}",
                wallpaper.shader_id.as_deref().unwrap_or("ronin_storm")
            ),
            Kind::Wgsl | Kind::Glsl => format!(
                "file:{}:{}",
                wallpaper.id,
                wallpaper
                    .path
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default()
            ),
            _ => return,
        };
        if key == self.active_key && !self.is_video {
            return;
        }
        self.is_video = false;
        self.active_key = key;

        let next_is_ronin = wallpaper.kind == Kind::Builtin
            && wallpaper.shader_id.as_deref() == Some("ronin_storm");
        let bgl = if next_is_ronin {
            &self.ronin_bgl
        } else {
            &self.shader_bgl
        };
        match load_shader_pipeline(
            &gpu.device,
            self.config.format,
            bgl,
            &self.vert_module,
            wallpaper,
        ) {
            Ok(pipeline) => {
                self.shader_pipeline = pipeline;
                self.is_ronin = next_is_ronin;
                self.last_shader_error = None;
            }
            Err(err) => {
                let msg = format!("Shader '{}' failed: {err}", wallpaper.title);
                append_log("daemon.log", "ERROR", &msg);
                self.last_shader_error = Some(msg);
                // Keep the previous valid shader pipeline running instead of crashing.
            }
        }
    }

    pub fn upload_video_frame(&mut self, gpu: &GpuContext, w: u32, h: u32, rgba: &[u8]) {
        if w == 0 || h == 0 || rgba.len() < (w as usize) * (h as usize) * 4 {
            return;
        }
        self.is_video = true;
        if self.video_tex_size != (w, h) {
            let (tex, bg) = create_video_texture_and_bg(
                &gpu.device,
                &self.video_bgl,
                &self.uniform_buf,
                &self.sampler,
                w,
                h,
                self.video_tex_format,
            );
            self.video_tex = tex;
            self.video_bg = bg;
            self.video_tex_size = (w, h);
        }
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.video_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &rgba[..(w as usize) * (h as usize) * 4],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
    }

    pub fn render(
        &mut self,
        gpu: &GpuContext,
        uniforms: &WallpaperUniforms,
        arena: Option<&ArenaUniforms>,
    ) -> Result<()> {
        gpu.queue
            .write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(uniforms));
        if self.is_ronin
            && let Some(data) = arena
        {
            gpu.queue
                .write_buffer(&self.arena_buf, 0, bytemuck::bytes_of(data));
        }

        let output = match self.surface.get_current_texture() {
            Ok(frame) => frame,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                self.surface.configure(&gpu.device, &self.config);
                return Ok(());
            }
            Err(wgpu::SurfaceError::Timeout) => return Ok(()),
            Err(err) => bail!("Acquire frame failed: {err}"),
        };

        let view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("m7wall-encoder"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("m7wall-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            if self.is_video {
                pass.set_pipeline(&self.video_pipeline);
                pass.set_bind_group(0, &self.video_bg, &[]);
            } else if self.is_ronin {
                pass.set_pipeline(&self.shader_pipeline);
                pass.set_bind_group(0, &self.ronin_bg, &[]);
            } else {
                pass.set_pipeline(&self.shader_pipeline);
                pass.set_bind_group(0, &self.shader_bg, &[]);
            }
            pass.draw(0..3, 0..1);
        }
        gpu.queue.submit(Some(encoder.finish()));
        output.present();
        Ok(())
    }
}

fn create_video_texture_and_bg(
    device: &wgpu::Device,
    bgl: &wgpu::BindGroupLayout,
    uniform_buf: &wgpu::Buffer,
    sampler: &wgpu::Sampler,
    width: u32,
    height: u32,
    tex_format: wgpu::TextureFormat,
) -> (wgpu::Texture, wgpu::BindGroup) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("m7wall-video-tex"),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: tex_format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("m7wall-video-bg"),
        layout: bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    });
    (tex, bg)
}

fn load_shader_pipeline(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    bgl: &wgpu::BindGroupLayout,
    vert_module: &wgpu::ShaderModule,
    wallpaper: &Wallpaper,
) -> Result<wgpu::RenderPipeline> {
    match wallpaper.kind {
        Kind::Builtin => {
            let src = match wallpaper.shader_id.as_deref() {
                Some("void_singularity") => SHADER_VOID,
                Some("koi_eclipse") => SHADER_KOI,
                _ => SHADER_RONIN,
            };
            build_shader_pipeline(
                device,
                format,
                bgl,
                vert_module,
                wgpu::ShaderSource::Wgsl(Cow::Borrowed(src)),
            )
        }
        Kind::Wgsl => {
            let path = wallpaper.path.as_deref().context("Shader path missing")?;
            let src = read_shader_file(path)?;
            build_shader_pipeline(
                device,
                format,
                bgl,
                vert_module,
                wgpu::ShaderSource::Wgsl(Cow::Owned(src)),
            )
        }
        Kind::Glsl => {
            let path = wallpaper.path.as_deref().context("Shader path missing")?;
            let src = read_shader_file(path)?;
            build_shader_pipeline(
                device,
                format,
                bgl,
                vert_module,
                wgpu::ShaderSource::Glsl {
                    shader: Cow::Owned(src),
                    stage: wgpu::naga::ShaderStage::Fragment,
                    defines: Default::default(),
                },
            )
        }
        _ => bail!("Not a shader wallpaper"),
    }
}

fn read_shader_file(path: &Path) -> Result<String> {
    let meta = fs::metadata(path).with_context(|| format!("Stat {}", path.display()))?;
    if meta.len() > 2 * 1024 * 1024 {
        bail!("Shader exceeds 2 MB limit");
    }
    fs::read_to_string(path).with_context(|| format!("Read {}", path.display()))
}

fn build_shader_pipeline(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    bgl: &wgpu::BindGroupLayout,
    vert_module: &wgpu::ShaderModule,
    source: wgpu::ShaderSource<'_>,
) -> Result<wgpu::RenderPipeline> {
    device.push_error_scope(wgpu::ErrorFilter::Validation);
    let frag_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("m7wall-frag"),
        source,
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("m7wall-shader-layout"),
        bind_group_layouts: &[bgl],
        push_constant_ranges: &[],
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("m7wall-shader-pipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: vert_module,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &frag_module,
            entry_point: Some("fs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    });
    if let Some(err) = pollster::block_on(device.pop_error_scope()) {
        bail!("{err}");
    }
    Ok(pipeline)
}

fn build_video_pipeline(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    bgl: &wgpu::BindGroupLayout,
    vert_module: &wgpu::ShaderModule,
) -> wgpu::RenderPipeline {
    let frag_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("m7wall-video-frag"),
        source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(VIDEO_WGSL)),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("m7wall-video-layout"),
        bind_group_layouts: &[bgl],
        push_constant_ranges: &[],
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("m7wall-video-pipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: vert_module,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &frag_module,
            entry_point: Some("fs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}
