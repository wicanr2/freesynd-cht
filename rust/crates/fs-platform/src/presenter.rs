// SPDX-License-Identifier: GPL-3.0-or-later
//! 以 wgpu 呈現畫布：上傳成貼圖，清黑後畫進 viewport 矩形。
//! 對應 C++ `SystemSDL::updateScreen` 的「清黑邊、SDL_RenderCopy 到 viewportRect_、present」。
//!
//! Rust 自有：
//! - 觸控模式另有一張視窗大小的覆蓋層貼圖，以 alpha 混合疊在畫布上（`touch_overlay` 模組畫內容）。
//! - Android 切背景時視窗銷毀，[`Presenter::suspend`] 只丟棄 surface，device、管線與貼圖保留；回前景時
//!   [`Presenter::resume`] 以同一個視窗重建 surface（設計文件 8.3 節）。

use std::sync::Arc;

use fs_engine::gfx::canvas::Canvas;
use winit::window::Window;

use crate::touch_overlay::OverlayImage;
use crate::viewport::Rect;

const SHADER: &str = r#"
@group(0) @binding(0) var t_canvas: texture_2d<f32>;
@group(0) @binding(1) var s_canvas: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    let xy = p[i];
    var o: VsOut;
    o.pos = vec4<f32>(xy, 0.0, 1.0);
    o.uv = vec2<f32>((xy.x + 1.0) * 0.5, (1.0 - xy.y) * 0.5);
    return o;
}

@fragment
fn fs_main(v: VsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(textureSample(t_canvas, s_canvas, v.uv).rgb, 1.0);
}

@fragment
fn fs_overlay(v: VsOut) -> @location(0) vec4<f32> {
    return textureSample(t_canvas, s_canvas, v.uv);
}
"#;

struct CanvasTexture {
    texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    width: u32,
    height: u32,
}

pub struct Presenter {
    /// 切背景時為 `None`。
    surface: Option<wgpu::Surface<'static>>,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    overlay_pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler_nearest: wgpu::Sampler,
    sampler_linear: wgpu::Sampler,
    canvas_format: wgpu::TextureFormat,
    tex: Option<CanvasTexture>,
    overlay: Option<CanvasTexture>,
    smooth: bool,
}

impl Presenter {
    pub fn new(instance: &wgpu::Instance, window: Arc<Window>, smooth: bool) -> Result<Presenter, String> {
        let size = window.inner_size();
        let surface = instance.create_surface(window).map_err(|e| format!("create_surface: {e}"))?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            force_fallback_adapter: false,
            compatible_surface: Some(&surface),
            apply_limit_buckets: false,
        }))
        .map_err(|e| format!("request_adapter: {e}"))?;
        log::info!(target: "Presenter", "adapter: {:?}", adapter.get_info());
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("freesynd"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        }))
        .map_err(|e| format!("request_device: {e}"))?;

        let caps = surface.get_capabilities(&adapter);
        // 優先非 sRGB 格式：調色盤數值就是顯示值，直接通過。只有 sRGB 時，畫布貼圖也用 sRGB，往返不失真。
        let surface_format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.has_srgb_suffix())
            .or_else(|| caps.formats.first().copied())
            .ok_or("surface 沒有可用格式")?;
        let canvas_format = if surface_format.has_srgb_suffix() {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };
        let present_mode = if caps.present_modes.contains(&wgpu::PresentMode::Fifo) {
            wgpu::PresentMode::Fifo
        } else {
            caps.present_modes[0]
        };
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or("surface 不支援此 adapter")?;
        config.format = surface_format;
        config.present_mode = present_mode;
        config.alpha_mode = caps.alpha_modes[0];
        surface.configure(&device, &config);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("canvas"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("canvas"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("canvas"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let make_pipeline = |entry: &str, blend: Option<wgpu::BlendState>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: surface_format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipeline = make_pipeline("fs_main", None);
        let overlay_pipeline = make_pipeline("fs_overlay", Some(wgpu::BlendState::ALPHA_BLENDING));
        let sampler = |filter: wgpu::FilterMode| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("canvas"),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                address_mode_w: wgpu::AddressMode::ClampToEdge,
                mag_filter: filter,
                min_filter: filter,
                ..Default::default()
            })
        };
        let sampler_nearest = sampler(wgpu::FilterMode::Nearest);
        let sampler_linear = sampler(wgpu::FilterMode::Linear);
        Ok(Presenter {
            surface: Some(surface),
            adapter,
            device,
            queue,
            config,
            pipeline,
            overlay_pipeline,
            layout,
            sampler_nearest,
            sampler_linear,
            canvas_format,
            tex: None,
            overlay: None,
            smooth,
        })
    }

    pub fn set_smooth(&mut self, smooth: bool) {
        if self.smooth != smooth {
            self.smooth = smooth;
            self.tex = None;
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        if let Some(s) = &self.surface {
            s.configure(&self.device, &self.config);
        }
    }

    /// 視窗銷毀（Android 切背景）：丟棄 surface，其餘保留。
    pub fn suspend(&mut self) {
        self.surface = None;
    }

    /// 是否有可用的 surface。
    pub fn has_surface(&self) -> bool {
        self.surface.is_some()
    }

    /// 視窗重建：以同一個視窗重建 surface。格式與原來不同時回傳錯誤，呼叫端改為整個重建。
    pub fn resume(&mut self, instance: &wgpu::Instance, window: Arc<Window>) -> Result<(), String> {
        let size = window.inner_size();
        let surface = instance.create_surface(window).map_err(|e| format!("create_surface: {e}"))?;
        let caps = surface.get_capabilities(&self.adapter);
        if !caps.formats.contains(&self.config.format) {
            return Err(format!("新 surface 不支援 {:?}", self.config.format));
        }
        self.config.width = size.width.max(1);
        self.config.height = size.height.max(1);
        surface.configure(&self.device, &self.config);
        self.surface = Some(surface);
        Ok(())
    }

    fn make_texture(&self, w: u32, h: u32, smooth: bool, label: &str) -> CanvasTexture {
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.canvas_format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = if smooth { &self.sampler_linear } else { &self.sampler_nearest };
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
            ],
        });
        CanvasTexture { texture, bind_group, width: w, height: h }
    }

    fn upload(&self, tex: &CanvasTexture, bytes: &[u8]) {
        let (w, h) = (tex.width, tex.height);
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            bytes,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
    }

    /// 上傳畫布並呈現在 viewport。
    pub fn present(&mut self, canvas: &Canvas, viewport: Rect) {
        self.present_with_overlay(canvas, viewport, None);
    }

    /// 同 [`Self::present`]，另把覆蓋層疊在整個視窗上。`overlay` 的第二個值為真時重新上傳。
    pub fn present_with_overlay(&mut self, canvas: &Canvas, viewport: Rect, overlay: Option<(&OverlayImage, bool)>) {
        let (w, h) = (canvas.width() as u32, canvas.height() as u32);
        if !self.tex.as_ref().is_some_and(|t| t.width == w && t.height == h) {
            self.tex = Some(self.make_texture(w, h, self.smooth, "canvas"));
        }
        if let Some(t) = &self.tex {
            self.upload(t, canvas.as_rgba_bytes());
        }
        if let Some((img, dirty)) = overlay {
            let fresh = !self.overlay.as_ref().is_some_and(|t| t.width == img.w && t.height == img.h);
            if fresh {
                self.overlay = Some(self.make_texture(img.w, img.h, false, "overlay"));
            }
            if (dirty || fresh)
                && let Some(t) = &self.overlay
            {
                self.upload(t, &img.px);
            }
        }
        let Some(surface) = &self.surface else { return };
        let frame = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                surface.configure(&self.device, &self.config);
                return;
            }
            other => {
                log::debug!(target: "Presenter", "skip frame: {other:?}");
                return;
            }
        };
        let Some(tex) = &self.tex else { return };
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("present") });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("present"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let sw = self.config.width as f32;
            let sh = self.config.height as f32;
            let x = (viewport.x as f32).clamp(0.0, sw);
            let y = (viewport.y as f32).clamp(0.0, sh);
            let vw = (viewport.w as f32).min(sw - x).max(1.0);
            let vh = (viewport.h as f32).min(sh - y).max(1.0);
            pass.set_viewport(x, y, vw, vh, 0.0, 1.0);
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &tex.bind_group, &[]);
            pass.draw(0..3, 0..1);
            if overlay.is_some()
                && let Some(o) = &self.overlay
            {
                pass.set_viewport(0.0, 0.0, sw, sh, 0.0, 1.0);
                pass.set_pipeline(&self.overlay_pipeline);
                pass.set_bind_group(0, &o.bind_group, &[]);
                pass.draw(0..3, 0..1);
            }
        }
        self.queue.submit([enc.finish()]);
        self.queue.present(frame);
    }
}
