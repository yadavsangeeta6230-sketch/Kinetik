use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    fs,
    num::NonZeroIsize,
    path::Path,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use kinetikwall_shared::{
    Config, Kind, Scaling, Wallpaper,
    shaders::{
        ARENA_BUFFER_BYTES, MAX_SHADER_BYTES, VERTEX, VERTEX_HLSL, compile_hlsl,
        find_precompiled_spirv, read_hlsl, uniforms, uses_arena_buffer, validate_wgsl_source,
    },
    validate_local_file,
};
use raw_window_handle::{
    RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle,
};
use wgpu::*;
use windows::Win32::{
    Foundation::{HWND, POINT},
    UI::{
        Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON},
        WindowsAndMessaging::{
            GWL_EXSTYLE, GetCursorPos, GetWindowLongPtrW, SWP_FRAMECHANGED, SWP_NOACTIVATE,
            SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos,
            WS_EX_NOREDIRECTIONBITMAP,
        },
    },
};

use crate::{arena, governor, shell::Bounds};

const OCCLUSION_POLL_INTERVAL: Duration = Duration::from_millis(300);
const KWALL_BUFFER_BYTES: u64 = 64; // 4 * float4

struct KwallPayload {
    photo: Option<(u32, u32, Vec<u8>)>,
    aux: Option<(u32, u32, Vec<u8>)>,
    img_size: [f32; 2],
}

enum Code {
    Wgsl {
        source: String,
        uses_arena: bool,
    },
    SpirV {
        words: Vec<u32>,
        uses_arena: bool,
        kwall: Option<Box<KwallPayload>>,
    },
    Hlsl {
        source: String,
        uses_arena: bool,
        kwall: Option<Box<KwallPayload>>,
    },
}

impl Code {
    fn uses_arena(&self) -> bool {
        match self {
            Self::Wgsl { uses_arena, .. }
            | Self::SpirV { uses_arena, .. }
            | Self::Hlsl { uses_arena, .. } => *uses_arena,
        }
    }

    fn kwall(&self) -> Option<&KwallPayload> {
        match self {
            Self::Hlsl { kwall, .. } | Self::SpirV { kwall, .. } => kwall.as_deref(),
            _ => None,
        }
    }

    fn load_rgba(path: &Path) -> Option<(u32, u32, Vec<u8>)> {
        let img = image::open(path).ok()?.to_rgba8();
        let (w, h) = img.dimensions();
        Some((w, h, img.into_raw()))
    }

    fn read(item: &Wallpaper, allow_passthrough: bool) -> Result<Self> {
        let path = item
            .path
            .as_deref()
            .context("Wallpaper source file is unavailable")?;
        if item.kind == Kind::Kwall {
            let manifest_path = validate_local_file(path, Some(MAX_SHADER_BYTES))?;
            let (manifest, dir) = crate::kwall::read_manifest(&manifest_path)?;
            let shader_path = validate_local_file(&dir.join(&manifest.shader), Some(MAX_SHADER_BYTES))?;
            let source = read_hlsl(&shader_path)?;
            let photo = manifest.photo.as_ref().and_then(|n| {
                let p = validate_local_file(&dir.join(n), Some(64 * 1024 * 1024)).ok()?;
                Self::load_rgba(&p)
            });
            let aux = manifest.aux.as_ref().and_then(|n| {
                let p = validate_local_file(&dir.join(n), Some(64 * 1024 * 1024)).ok()?;
                Self::load_rgba(&p)
            });
            let payload = Some(Box::new(KwallPayload {
                photo,
                aux,
                img_size: [manifest.width.max(1) as f32, manifest.height.max(1) as f32],
            }));
            if let Some(words) = find_precompiled_spirv(&shader_path) {
                return Ok(Self::SpirV {
                    words,
                    uses_arena: false,
                    kwall: payload,
                });
            }
            return match compile_hlsl(&shader_path) {
                Ok(words) => Ok(Self::SpirV {
                    words,
                    uses_arena: false,
                    kwall: payload,
                }),
                Err(_) if allow_passthrough => Ok(Self::Hlsl {
                    source,
                    uses_arena: false,
                    kwall: payload,
                }),
                Err(dxc_err) => Err(dxc_err),
            };
        }
        let path = validate_local_file(path, Some(MAX_SHADER_BYTES))?;
        if item.kind == Kind::Wgsl {
            let source = fs::read_to_string(&path).context("Shader file must be valid UTF-8")?;
            validate_wgsl_source(&source)?;
            let uses_arena = uses_arena_buffer(&source);
            return Ok(Self::Wgsl { source, uses_arena });
        }
        let source = read_hlsl(&path)?;
        let uses_arena = uses_arena_buffer(&source);
        if let Some(words) = find_precompiled_spirv(&path) {
            return Ok(Self::SpirV {
                words,
                uses_arena,
                kwall: None,
            });
        }
        match compile_hlsl(&path) {
            Ok(words) => Ok(Self::SpirV {
                words,
                uses_arena,
                kwall: None,
            }),
            Err(_) if allow_passthrough => {
                // Universal Windows fallback: compile HLSL in-process via built-in d3dcompiler_47.dll
                // when no SPIR-V-capable dxc.exe is present on the user's machine.
                Ok(Self::Hlsl {
                    source,
                    uses_arena,
                    kwall: None,
                })
            }
            Err(dxc_err) => Err(dxc_err),
        }
    }
}

pub(crate) struct Gpu {
    pub(crate) instance: Instance,
    pub(crate) adapter: Adapter,
    pub(crate) device: Device,
    pub(crate) queue: Queue,
}

impl Gpu {
    pub(crate) fn instance() -> Instance {
        let mut desc = InstanceDescriptor::new_without_display_handle();
        desc.backends = Backends::DX12 | Backends::VULKAN | Backends::GL;
        Instance::new(desc)
    }

    pub(crate) fn new(instance: Instance, surface: Option<&Surface<'_>>) -> Result<Self> {
        let adapter = pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
            power_preference: PowerPreference::LowPower,
            compatible_surface: surface,
            ..Default::default()
        }))
        .or_else(|_| {
            pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
                power_preference: PowerPreference::None,
                compatible_surface: surface,
                ..Default::default()
            }))
        })
        .or_else(|_| {
            pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
                power_preference: PowerPreference::None,
                compatible_surface: surface,
                force_fallback_adapter: true,
                ..Default::default()
            }))
        })
        .context("No compatible graphics adapter found")?;
        let required_features = if adapter.features().contains(Features::PASSTHROUGH_SHADERS) {
            Features::PASSTHROUGH_SHADERS
        } else {
            Features::empty()
        };
        let memory_hints = MemoryHints::Manual {
            suballocated_device_memory_block_size: 4 * 1024 * 1024..16 * 1024 * 1024,
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&DeviceDescriptor {
            required_features,
            // SAFETY: Passthrough shaders only run validated local HLSL compiled by D3DCompile.
            experimental_features: unsafe { ExperimentalFeatures::enabled() },
            memory_hints: memory_hints.clone(),
            ..Default::default()
        }))
        .or_else(|_| {
            pollster::block_on(adapter.request_device(&DeviceDescriptor {
                required_features,
                required_limits: Limits::downlevel_defaults().using_resolution(adapter.limits()),
                // SAFETY: Passthrough shaders only run validated local HLSL compiled by D3DCompile.
                experimental_features: unsafe { ExperimentalFeatures::enabled() },
                memory_hints,
                ..Default::default()
            }))
        })?;
        let info = adapter.get_info();
        let vram = crate::video::dedicated_vram_mb();
        kinetikwall_shared::append_log(
            "daemon.log",
            "INFO",
            &format!(
                "Selected GPU adapter=\"{}\" backend={:?} type={:?} vram_mb={} lite={}",
                info.name,
                info.backend,
                info.device_type,
                vram.map_or_else(|| "shared/0".into(), |m| m.to_string()),
                crate::video::is_lite_vram(vram),
            ),
        );
        Ok(Self {
            instance,
            adapter,
            device,
            queue,
        })
    }
}

pub struct Shader {
    pipeline: RenderPipeline,
    uniforms: Buffer,
    arena_buffer: Option<Buffer>,
    kwall_buffer: Option<Buffer>,
    kwall_img_size: [f32; 2],
    group: BindGroup,
    tex_group: Option<BindGroup>,
    sampler_group: Option<BindGroup>,
    _textures: Vec<Texture>,
}

fn upload_rgba_texture(gpu: &Gpu, pixels: Option<&(u32, u32, Vec<u8>)>) -> Texture {
    let fallback = (1u32, 1u32, vec![0u8, 0, 0, 255]);
    let (w, h, data) = pixels.unwrap_or(&fallback);
    let size = Extent3d {
        width: (*w).max(1),
        height: (*h).max(1),
        depth_or_array_layers: 1,
    };
    let tex = gpu.device.create_texture(&TextureDescriptor {
        label: Some("Kwall texture"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba8Unorm,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    gpu.queue.write_texture(
        tex.as_image_copy(),
        data,
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * size.width),
            rows_per_image: Some(size.height),
        },
        size,
    );
    tex
}

impl Shader {
    fn new(gpu: &Gpu, item: &Wallpaper, format: TextureFormat) -> Result<Self> {
        let allow_passthrough = gpu
            .device
            .features()
            .contains(Features::PASSTHROUGH_SHADERS);
        let code = Code::read(item, allow_passthrough)?;
        let wants_arena = code.uses_arena();
        let kwall_payload = code.kwall();
        let wants_kwall = kwall_payload.is_some();
        let kwall_img_size = kwall_payload.map_or([1920.0, 1080.0], |k| k.img_size);
        let d = &gpu.device;
        let errors = d.push_error_scope(ErrorFilter::Validation);
        let (vertex, fragment) = match &code {
            Code::Wgsl { source: wgsl, .. } => (
                d.create_shader_module(ShaderModuleDescriptor {
                    label: Some("Fullscreen triangle"),
                    source: ShaderSource::Wgsl(VERTEX.into()),
                }),
                d.create_shader_module(ShaderModuleDescriptor {
                    label: Some(&item.title),
                    source: ShaderSource::Wgsl(Cow::Borrowed(wgsl)),
                }),
            ),
            Code::SpirV { words, .. } => (
                d.create_shader_module(ShaderModuleDescriptor {
                    label: Some("Fullscreen triangle"),
                    source: ShaderSource::Wgsl(VERTEX.into()),
                }),
                d.create_shader_module(ShaderModuleDescriptor {
                    label: Some(&item.title),
                    source: ShaderSource::SpirV(Cow::Borrowed(words)),
                }),
            ),
            Code::Hlsl { source: hlsl, .. } => {
                // SAFETY: Both HLSL shaders have been validated (no null bytes / #include) and
                // match the fixed M7Uniforms cbuffer (b0), optional M7Arena (b1), and SV_VertexID/TEXCOORD0 signature.
                unsafe {
                    (
                        d.create_shader_module_passthrough(ShaderModuleDescriptorPassthrough {
                            label: Some("Fullscreen triangle HLSL"),
                            entry_points: Cow::Borrowed(&[PassthroughShaderEntryPoint {
                                name: Cow::Borrowed("vs_main"),
                                workgroup_size: (0, 0, 0),
                            }]),
                            hlsl: Some(Cow::Borrowed(VERTEX_HLSL)),
                            ..Default::default()
                        }),
                        d.create_shader_module_passthrough(ShaderModuleDescriptorPassthrough {
                            label: Some(&item.title),
                            entry_points: Cow::Borrowed(&[PassthroughShaderEntryPoint {
                                name: Cow::Borrowed("fs_main"),
                                workgroup_size: (0, 0, 0),
                            }]),
                            hlsl: Some(Cow::Borrowed(hlsl)),
                            ..Default::default()
                        }),
                    )
                }
            }
        };
        let uniforms = d.create_buffer(&BufferDescriptor {
            label: Some("Wallpaper uniforms"),
            size: 80,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let arena_buffer = wants_arena.then(|| {
            d.create_buffer(&BufferDescriptor {
                label: Some("Wallpaper arena state"),
                size: ARENA_BUFFER_BYTES as u64,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        let kwall_buffer = wants_kwall.then(|| {
            d.create_buffer(&BufferDescriptor {
                label: Some("Kwall state"),
                size: KWALL_BUFFER_BYTES,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        let mut layout_entries = vec![BindGroupLayoutEntry {
            binding: 0,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Buffer {
                ty: BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: BufferSize::new(80),
            },
            count: None,
        }];
        if wants_arena {
            layout_entries.push(BindGroupLayoutEntry {
                binding: 1,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: BufferSize::new(ARENA_BUFFER_BYTES as u64),
                },
                count: None,
            });
        } else if wants_kwall {
            layout_entries.push(BindGroupLayoutEntry {
                binding: 1,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: BufferSize::new(KWALL_BUFFER_BYTES),
                },
                count: None,
            });
        }
        let layout = d.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: None,
            entries: &layout_entries,
        });
        let mut group_entries = vec![BindGroupEntry {
            binding: 0,
            resource: uniforms.as_entire_binding(),
        }];
        if let Some(buf) = &arena_buffer {
            group_entries.push(BindGroupEntry {
                binding: 1,
                resource: buf.as_entire_binding(),
            });
        } else if let Some(buf) = &kwall_buffer {
            group_entries.push(BindGroupEntry {
                binding: 1,
                resource: buf.as_entire_binding(),
            });
        }
        let group = d.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &group_entries,
        });

        let mut _textures = Vec::new();
        let (tex_layout, tex_group, sampler_layout, sampler_group) = if let Some(kw) = kwall_payload {
            let photo_tex = upload_rgba_texture(gpu, kw.photo.as_ref());
            let aux_tex = upload_rgba_texture(gpu, kw.aux.as_ref());
            let photo_view = photo_tex.create_view(&TextureViewDescriptor::default());
            let aux_view = aux_tex.create_view(&TextureViewDescriptor::default());
            let sampler = d.create_sampler(&SamplerDescriptor {
                label: Some("Kwall linear sampler"),
                address_mode_u: AddressMode::ClampToEdge,
                address_mode_v: AddressMode::ClampToEdge,
                mag_filter: FilterMode::Linear,
                min_filter: FilterMode::Linear,
                mipmap_filter: MipmapFilterMode::Linear,
                ..Default::default()
            });
            let tl = d.create_bind_group_layout(&BindGroupLayoutDescriptor {
                label: None,
                entries: &[
                    BindGroupLayoutEntry {
                        binding: 0,
                        visibility: ShaderStages::FRAGMENT,
                        ty: BindingType::Texture {
                            sample_type: TextureSampleType::Float { filterable: true },
                            view_dimension: TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    BindGroupLayoutEntry {
                        binding: 1,
                        visibility: ShaderStages::FRAGMENT,
                        ty: BindingType::Texture {
                            sample_type: TextureSampleType::Float { filterable: true },
                            view_dimension: TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                ],
            });
            let tg = d.create_bind_group(&BindGroupDescriptor {
                label: None,
                layout: &tl,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: BindingResource::TextureView(&photo_view),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::TextureView(&aux_view),
                    },
                ],
            });
            let sl = d.create_bind_group_layout(&BindGroupLayoutDescriptor {
                label: None,
                entries: &[BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                }],
            });
            let sg = d.create_bind_group(&BindGroupDescriptor {
                label: None,
                layout: &sl,
                entries: &[BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::Sampler(&sampler),
                }],
            });
            _textures.push(photo_tex);
            _textures.push(aux_tex);
            (Some(tl), Some(tg), Some(sl), Some(sg))
        } else {
            (None, None, None, None)
        };
        let pipeline_layout = if let (Some(tl), Some(sl)) = (&tex_layout, &sampler_layout) {
            d.create_pipeline_layout(&PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[Some(&layout), Some(tl), Some(sl)],
                immediate_size: 0,
            })
        } else {
            d.create_pipeline_layout(&PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            })
        };
        let pipeline = d.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some(&item.title),
            layout: Some(&pipeline_layout),
            vertex: VertexState {
                module: &vertex,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(FragmentState {
                module: &fragment,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            primitive: PrimitiveState::default(),
            depth_stencil: None,
            multisample: MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        if let Some(error) = pollster::block_on(errors.pop()) {
            bail!("{}: {error}", item.title);
        }
        Ok(Self {
            pipeline,
            uniforms,
            arena_buffer,
            kwall_buffer,
            kwall_img_size,
            group,
            tex_group,
            sampler_group,
            _textures,
        })
    }

    fn draw(
        &self,
        gpu: &Gpu,
        target: &Texture,
        data: [f32; 20],
        arena_data: Option<&arena::ArenaUniforms>,
        kwall_data: Option<[f32; 16]>,
        encoder: &mut CommandEncoder,
    ) {
        gpu.queue
            .write_buffer(&self.uniforms, 0, bytemuck::cast_slice(&data));
        if let (Some(buf), Some(state)) = (&self.arena_buffer, arena_data) {
            gpu.queue.write_buffer(buf, 0, bytemuck::bytes_of(state));
        }
        if let (Some(buf), Some(state)) = (&self.kwall_buffer, kwall_data) {
            gpu.queue.write_buffer(buf, 0, bytemuck::cast_slice(&state));
        }
        let view = target.create_view(&TextureViewDescriptor::default());
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            color_attachments: &[Some(RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: Operations {
                    load: LoadOp::Clear(Color::BLACK),
                    store: StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        if let (Some(tg), Some(sg)) = (&self.tex_group, &self.sampler_group) {
            pass.set_bind_group(1, tg, &[]);
            pass.set_bind_group(2, sg, &[]);
        }
        pass.draw(0..3, 0..1);
    }
}

pub struct DesktopShader {
    hwnd: HWND,
    surface: Surface<'static>,
    surface_config: SurfaceConfiguration,
    shader: Shader,
    gpu: Arc<Gpu>,
    started: Instant,
    source_aspect: f32,
    origin: [i32; 2],
    window_size: [u32; 2],
    occlusion: Cell<(Instant, bool)>,
    arena: Option<RefCell<(arena::Arena, Instant)>>,
    click_state: Cell<(bool, f32, Instant)>,
}

fn client_dimensions(hwnd: HWND, fallback: Bounds) -> (u32, u32) {
    let mut rect = windows::Win32::Foundation::RECT::default();
    // SAFETY: Read-only client rect query on a live daemon-owned window.
    if unsafe { windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rect) }.is_ok() {
        let w = rect.right.saturating_sub(rect.left);
        let h = rect.bottom.saturating_sub(rect.top);
        if w > 0 && h > 0 {
            return (w as u32, h as u32);
        }
    }
    (fallback.width.max(1), fallback.height.max(1))
}

fn surface_render_size(
    width: u32,
    height: u32,
    backend: Backend,
    render_scale_pct: u8,
    lite: bool,
    max_dim: u32,
) -> (u32, u32) {
    let max_dim = max_dim.max(1);
    let scale = (f64::from(render_scale_pct.clamp(50, 125)) / 100.0).clamp(0.5, 1.25);
    let w = ((width as f64 * scale).round() as u32).clamp(1, max_dim);
    let h = ((height as f64 * scale).round() as u32).clamp(1, max_dim);
    if backend != Backend::Dx12 || !lite {
        return (w, h);
    }
    let (max_w, max_h) = (1280u32.min(max_dim), 720u32.min(max_dim));
    if w <= max_w && h <= max_h {
        return (w, h);
    }
    let cap = (max_w as f64 / w as f64).min(max_h as f64 / h as f64);
    (
        ((w as f64 * cap).round() as u32).clamp(1, max_dim),
        ((h as f64 * cap).round() as u32).clamp(1, max_dim),
    )
}

impl DesktopShader {
    pub fn new(
        shared_gpu: Option<&Arc<Gpu>>,
        hwnd: HWND,
        bounds: Bounds,
        item: &Wallpaper,
        render_scale_pct: u8,
        lite: bool,
    ) -> Result<(Self, Arc<Gpu>)> {
        let hwnd_raw = hwnd;
        let hwnd = NonZeroIsize::new(hwnd.0 as isize).context("Missing desktop window")?;
        let instance = shared_gpu.map_or_else(Gpu::instance, |g| g.instance.clone());
        // SAFETY: The window and renderer outlive this surface.
        let surface = unsafe {
            instance.create_surface_unsafe(SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(RawDisplayHandle::Windows(WindowsDisplayHandle::new())),
                raw_window_handle: RawWindowHandle::Win32(Win32WindowHandle::new(hwnd)),
            })
        }?;
        let gpu = match shared_gpu {
            Some(existing) if existing.adapter.is_surface_supported(&surface) => existing.clone(),
            _ => Arc::new(Gpu::new(instance, Some(&surface))?),
        };
        let info = gpu.adapter.get_info();
        if info.backend == Backend::Gl {
            // OpenGL/WGL presents via GDI redirection and is invisible when
            // WS_EX_NOREDIRECTIONBITMAP is set on the target window.
            // SAFETY: hwnd_raw is a live daemon-owned child window on this thread.
            unsafe {
                let ex_style = GetWindowLongPtrW(hwnd_raw, GWL_EXSTYLE);
                let stripped = ex_style & !(WS_EX_NOREDIRECTIONBITMAP.0 as isize);
                if stripped != ex_style {
                    SetWindowLongPtrW(hwnd_raw, GWL_EXSTYLE, stripped);
                    let _ = SetWindowPos(
                        hwnd_raw,
                        None,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                    );
                }
            }
        }
        let effective_lite = lite;
        let max_dim = gpu.device.limits().max_texture_dimension_2d;
        let (client_w, client_h) = client_dimensions(hwnd_raw, bounds);
        let (render_w, render_h) = surface_render_size(
            client_w,
            client_h,
            info.backend,
            render_scale_pct,
            effective_lite,
            max_dim,
        );
        let mut surface_config = surface
            .get_default_config(&gpu.adapter, render_w, render_h)
            .context("Wallpaper surface is incompatible with this GPU")?;
        let caps = surface.get_capabilities(&gpu.adapter);
        if caps.alpha_modes.contains(&CompositeAlphaMode::Opaque) {
            surface_config.alpha_mode = CompositeAlphaMode::Opaque;
        }
        surface_config.desired_maximum_frame_latency = 2;
        surface_config.present_mode = PresentMode::Fifo;
        surface.configure(&gpu.device, &surface_config);
        let shader = Shader::new(&gpu, item, surface_config.format)?;
        let arena = shader
            .arena_buffer
            .is_some()
            .then(|| RefCell::new((arena::Arena::new(), Instant::now())));
        let desktop = Self {
            hwnd: hwnd_raw,
            surface,
            surface_config,
            shader,
            gpu: gpu.clone(),
            started: Instant::now(),
            source_aspect: item.width as f32 / item.height.max(1) as f32,
            origin: [bounds.x, bounds.y],
            window_size: [bounds.width.max(1), bounds.height.max(1)],
            occlusion: Cell::new((Instant::now() - OCCLUSION_POLL_INTERVAL, false)),
            arena,
            click_state: Cell::new((false, 0.0, Instant::now())),
        };
        // Present frame 0 before ShowWindow so newly attached surfaces never flash blank.
        desktop.draw_inner(&Config::default(), [0.0; 4], false)?;
        Ok((desktop, gpu))
    }

    fn is_occluded(&self) -> bool {
        let (last_at, last_val) = self.occlusion.get();
        if last_at.elapsed() < OCCLUSION_POLL_INTERVAL {
            return last_val;
        }
        let occluded = governor::is_hwnd_occluded(self.hwnd);
        self.occlusion.set((Instant::now(), occluded));
        occluded
    }

    pub fn draw(&self, config: &Config, audio: [f32; 4]) -> Result<()> {
        self.draw_inner(config, audio, true)
    }

    fn draw_inner(&self, config: &Config, audio: [f32; 4], check_occlusion: bool) -> Result<()> {
        if self.surface_config.width == 0
            || self.surface_config.height == 0
            || (check_occlusion && self.is_occluded())
        {
            return Ok(());
        }
        use CurrentSurfaceTexture::*;
        let frame = match self.surface.get_current_texture() {
            Success(frame) | Suboptimal(frame) => frame,
            Timeout | Occluded => return Ok(()),
            Outdated => {
                self.surface
                    .configure(&self.gpu.device, &self.surface_config);
                return Ok(());
            }
            Lost => bail!("The desktop graphics surface was lost"),
            Validation => bail!("The desktop graphics surface failed validation"),
        };
        let (w, h) = (self.surface_config.width, self.surface_config.height);
        let mouse = if config.mouse_interactive {
            cursor_uniform(self.origin, self.window_size)
        } else {
            [0.5, 0.5, 0.0, 0.0]
        };
        let (was_down, mut pulse, last_t) = self.click_state.get();
        let now_t = Instant::now();
        let dt_click = now_t.saturating_duration_since(last_t).as_secs_f32().min(0.2);
        let is_down = mouse[2] > 0.5;
        if is_down && !was_down {
            pulse = 1.0;
        } else {
            pulse = (pulse - dt_click * 0.85).max(0.0);
        }
        self.click_state.set((is_down, pulse, now_t));

        let arena_data = self.arena.as_ref().map(|cell| {
            let mut guard = cell.borrow_mut();
            let now = Instant::now();
            let dt = now.saturating_duration_since(guard.1).as_secs_f32();
            guard.1 = now;
            guard.0.step(dt, w as f32 / h.max(1) as f32, mouse)
        });
        let kwall_data = self.shader.kwall_buffer.is_some().then(|| {
            let (mood_hue, _mood_sat, light) = config.kwall_mood.params();
            [
                light[0],
                light[1],
                light[2],
                mood_hue,
                config.brightness,
                config.contrast,
                config.saturation,
                config.vignette,
                self.shader.kwall_img_size[0],
                self.shader.kwall_img_size[1],
                config.hue_shift,
                pulse,
                config.blur,
                config.shader_quality.factor(),
                0.0,
                0.0,
            ]
        });
        let data = uniforms(
            [w, h],
            self.started.elapsed().as_secs_f32() * config.shader_speed,
            config.shader_color,
            audio,
            mouse,
            config.scaling,
            self.source_aspect,
        );
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        self.shader.draw(
            &self.gpu,
            &frame.texture,
            data,
            arena_data.as_ref(),
            kwall_data,
            &mut encoder,
        );
        self.gpu.queue.submit([encoder.finish()]);
        self.gpu.queue.present(frame);
        Ok(())
    }
}

fn cursor_uniform(origin: [i32; 2], dimensions: [u32; 2]) -> [f32; 4] {
    let mut point = POINT::default();
    // SAFETY: The pointer is a valid writable Win32 point.
    if unsafe { GetCursorPos(&mut point) }.is_err() {
        return [0.0; 4];
    }
    let [width, height] = dimensions;
    let x = point.x - origin[0];
    let y = point.y - origin[1];
    let inside = x >= 0 && y >= 0 && x < width as i32 && y < height as i32;
    [
        x as f32 / width.max(1) as f32,
        y as f32 / height.max(1) as f32,
        // SAFETY: This query only reads the left mouse-button state.
        (unsafe { GetAsyncKeyState(VK_LBUTTON.0.into()) } as u16 & 0x8000 != 0) as u8 as f32,
        inside as u8 as f32,
    ]
}

pub fn thumbnail(item: &Wallpaper, path: &Path) -> Result<()> {
    const W: u32 = 640;
    const H: u32 = 360;
    let gpu = Gpu::new(Gpu::instance(), None)?;
    let format = TextureFormat::Rgba8Unorm;
    let shader = Shader::new(&gpu, item, format)?;
    let size = Extent3d {
        width: W,
        height: H,
        depth_or_array_layers: 1,
    };
    let texture = gpu.device.create_texture(&TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let buffer = gpu.device.create_buffer(&BufferDescriptor {
        label: None,
        size: (W * H * 4) as u64,
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    let demo_arena = shader
        .arena_buffer
        .is_some()
        .then(arena::Arena::demo_uniforms);
    let demo_kwall = shader.kwall_buffer.is_some().then(|| {
        [
            0.30,
            1.0,
            0.45,
            0.0,
            1.0,
            1.0,
            1.0,
            0.0,
            shader.kwall_img_size[0],
            shader.kwall_img_size[1],
            0.0,
            0.0,
            0.0,
            1.0,
            0.0,
            0.0,
        ]
    });
    shader.draw(
        &gpu,
        &texture,
        uniforms(
            [W, H],
            2.4,
            [255; 3],
            [0.35, 0.25, 0.2, 0.3],
            [0.62, 0.56, 1.0, 1.0],
            Scaling::Fill,
            16.0 / 9.0,
        ),
        demo_arena.as_ref(),
        demo_kwall,
        &mut encoder,
    );
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        TexelCopyBufferInfo {
            buffer: &buffer,
            layout: TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(W * 4),
                rows_per_image: Some(H),
            },
        },
        size,
    );
    let index = gpu.queue.submit([encoder.finish()]);
    let (tx, rx) = mpsc::channel();
    buffer.slice(..).map_async(MapMode::Read, move |result| {
        let _ = tx.send(result);
    });
    gpu.device.poll(PollType::Wait {
        submission_index: index,
        timeout: Some(Duration::from_secs(5)),
    })?;
    rx.recv_timeout(Duration::from_secs(2))??;
    let pixels = buffer.slice(..).get_mapped_range()?;
    save_png(path, W, H, &pixels)
}

pub fn save_png(path: &Path, width: u32, height: u32, pixels: &[u8]) -> Result<()> {
    let file = fs::File::create(path)?;
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(pixels)?;
    Ok(())
}
