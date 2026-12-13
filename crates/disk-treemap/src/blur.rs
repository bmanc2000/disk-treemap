//! The treemap tooltip's frosted-glass background, and the fade that makes the treemap uniformly
//! see-through.
//!
//! Each frame that shows the tooltip, the treemap's tiles are redrawn as plain rectangles into a
//! small offscreen texture, which is blurred in two passes (horizontal, then vertical). The
//! tooltip then draws the blurred texture behind itself, clipped to its rounded rectangle and
//! tinted. Text is left out of the offscreen copy: it would be blurred away anyway.
//!
//! This needs eframe's wgpu renderer; [`GpuBlur::install`] reports whether it is available.

use eframe::egui::{self, Rect, Shape};
use eframe::egui_wgpu::{self, wgpu, CallbackResources, CallbackTrait, ScreenDescriptor};
use std::borrow::Cow;
use std::num::NonZeroU64;
use std::sync::Arc;

/// Slots for per-draw data, one per frosted shape that can be on screen at once: the tooltip,
/// and each floating panel's window (`SLOT_PANEL + Dock::index`).
pub const SLOT_TOOLTIP: u32 = 0;
pub const SLOT_PANEL: u32 = 1;
const SLOTS: u64 = 4;

/// Bytes per tile instance: a rectangle (4 × f32, points) and an sRGB colour (4 × u8).
pub const INSTANCE_BYTES: usize = 20;
const PANEL_UNIFORM_BYTES: u64 = 64;

/// The treemap as plain rectangles, ready to upload. Rebuilt when the layout or theme changes.
#[derive(Default)]
pub struct Scene {
    /// Changes whenever the contents change, so the GPU copy is only re-uploaded then.
    pub version: u64,
    pub instances: Vec<u8>,
}

impl Scene {
    pub fn push(&mut self, r: Rect, color: egui::Color32) {
        for v in [r.min.x, r.min.y, r.max.x, r.max.y] {
            self.instances.extend_from_slice(&v.to_le_bytes());
        }
        self.instances.extend_from_slice(&color.to_array());
    }

    fn count(&self) -> u32 {
        (self.instances.len() / INSTANCE_BYTES) as u32
    }
}

/// What a frosted shape needs to draw the blurred treemap behind it this frame.
#[derive(Clone)]
pub struct Backdrop {
    pub scene: Arc<Scene>,
    /// Blur radius in points.
    pub radius: f32,
    /// The main window's frame number: the blur is rendered once per frame, by whichever
    /// frosted shape (in whichever window) is drawn first.
    pub frame: u64,
    /// The main window's client area: its size in points, and where it is on the screen.
    pub window: Rect,
    /// The main window's pixels per point.
    pub pixels_per_point: f32,
}

impl Backdrop {
    /// A shape that paints the blurred treemap inside `rect`, with rounded corners, tinted with
    /// `tint` (the panel's own translucent fill, which is then left out of the frame). Blending
    /// the two before the window's opacity is applied keeps a see-through window exactly that
    /// see-through behind the panels.
    pub fn shape(&self, rect: Rect, corner: f32, slot: u32, tint: egui::Color32) -> Shape {
        self.shape_in(rect, corner, slot, tint, None)
    }

    /// Like [`Self::shape`], for a shape in another window (a floating panel's) whose client
    /// area starts at `window_origin` on the screen (points). Where that window lies over the
    /// main one, it shows the blurred treemap under it; elsewhere, the tint, solid.
    pub fn shape_in(
        &self,
        rect: Rect,
        corner: f32,
        slot: u32,
        tint: egui::Color32,
        window_origin: Option<egui::Pos2>,
    ) -> Shape {
        Shape::Callback(egui_wgpu::Callback::new_paint_callback(
            rect,
            PanelCallback {
                backdrop: self.clone(),
                rect,
                corner,
                slot,
                tint,
                opacity: crate::style::window_opacity(),
                offset: window_origin.map_or(egui::Vec2::ZERO, |o| o - self.window.min),
            },
        ))
    }
}

struct PanelCallback {
    backdrop: Backdrop,
    rect: Rect,
    corner: f32,
    slot: u32,
    /// The panel's fill, blended over the blur.
    tint: egui::Color32,
    /// The window's opacity over the desktop.
    opacity: f32,
    /// Where the drawing window's client area is relative to the main window's (points): zero
    /// in the main window.
    offset: egui::Vec2,
}

impl CallbackTrait for PanelCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(gpu) = resources.get_mut::<GpuBlur>() else {
            return Vec::new();
        };
        if gpu.rendered_frame != Some(self.backdrop.frame) {
            gpu.rendered_frame = Some(self.backdrop.frame);
            gpu.render(device, queue, encoder, &self.backdrop);
        }
        // `screen` is the window being drawn; the blurred texture covers the main window.
        let ppp = screen.pixels_per_point;
        let main_ppp = self.backdrop.pixels_per_point;
        let main_px = self.backdrop.window.size() * main_ppp;
        let r = self.rect;
        let data = f32_bytes(
            &[
                r.min.x * ppp,
                r.min.y * ppp,
                r.max.x * ppp,
                r.max.y * ppp,
                main_px.x,
                main_px.y,
                self.corner * ppp,
                if gpu.linear_output { 1.0 } else { 0.0 },
            ]
            .into_iter()
            .chain(self.tint.to_normalized_gamma_f32())
            .chain([self.offset.x, self.offset.y, 1.0 / ppp, main_ppp])
            .collect::<Vec<_>>(),
        );
        queue.write_buffer(
            &gpu.panel_uniform,
            self.slot.min(SLOTS as u32 - 1) as u64 * gpu.slot_stride,
            &data,
        );
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &CallbackResources,
    ) {
        let Some(gpu) = resources.get::<GpuBlur>() else {
            return;
        };
        let offset = self.slot.min(SLOTS as u32 - 1) * gpu.slot_stride as u32;
        pass.set_pipeline(&gpu.panel_pipeline);
        pass.set_bind_group(0, &gpu.panel_group, &[offset]);
        pass.set_blend_constant(opacity_color(self.opacity));
        pass.draw(0..3, 0..1);
    }
}

fn opacity_color(a: f32) -> wgpu::Color {
    let a = a.clamp(0.0, 1.0) as f64;
    wgpu::Color {
        r: a,
        g: a,
        b: a,
        a,
    }
}

/// A shape that multiplies everything painted so far inside `rect` by `opacity`, colour and
/// alpha alike: on a see-through window, that makes the treemap uniformly translucent however
/// many tiles overlap. Needs the wgpu renderer ([`GpuBlur::install`]).
pub fn fade(rect: Rect, opacity: f32) -> Shape {
    Shape::Callback(egui_wgpu::Callback::new_paint_callback(
        rect,
        FadeCallback { opacity },
    ))
}

struct FadeCallback {
    opacity: f32,
}

impl CallbackTrait for FadeCallback {
    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &CallbackResources,
    ) {
        let Some(gpu) = resources.get::<GpuBlur>() else {
            return;
        };
        // egui sets the viewport to the callback's rect, which the triangle covers.
        pass.set_pipeline(&gpu.fade_pipeline);
        pass.set_blend_constant(opacity_color(self.opacity));
        pass.draw(0..3, 0..1);
    }
}

/// GPU objects for the blur, kept in egui-wgpu's callback resources.
pub struct GpuBlur {
    linear_output: bool,
    slot_stride: u64,
    sampler: wgpu::Sampler,
    tile_pipeline: wgpu::RenderPipeline,
    tile_uniform: wgpu::Buffer,
    tile_group: wgpu::BindGroup,
    blur_pipeline: wgpu::RenderPipeline,
    blur_layout: wgpu::BindGroupLayout,
    blur_uniforms: [wgpu::Buffer; 2],
    panel_pipeline: wgpu::RenderPipeline,
    fade_pipeline: wgpu::RenderPipeline,
    panel_layout: wgpu::BindGroupLayout,
    panel_uniform: wgpu::Buffer,
    // Size-dependent: the two ping-pong textures and the bind groups that read them.
    size: [u32; 2],
    targets: [(wgpu::Texture, wgpu::TextureView); 2],
    blur_groups: [wgpu::BindGroup; 2],
    panel_group: wgpu::BindGroup,
    instances: wgpu::Buffer,
    instance_count: u32,
    scene_version: Option<u64>,
    rendered_frame: Option<u64>,
}

const OFFSCREEN_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

impl GpuBlur {
    /// Set up the blur if eframe is drawing with wgpu. Returns a description of the graphics
    /// adapter, or `None` if blur isn't available.
    pub fn install(cc: &eframe::CreationContext<'_>) -> Option<String> {
        let rs = cc.wgpu_render_state.as_ref()?;
        let blur = Self::new(&rs.device, rs.target_format);
        rs.renderer.write().callback_resources.insert(blur);
        let info = rs.adapter.get_info();
        Some(format!("{} ({:?})", info.name, info.backend))
    }

    fn new(device: &wgpu::Device, target: wgpu::TextureFormat) -> Self {
        let shader = |label, src: &'static str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(src)),
            })
        };
        let tiles_wgsl = shader("dtm_blur_tiles", TILES_WGSL);
        let blur_wgsl = shader("dtm_blur_pass", BLUR_WGSL);
        let panel_wgsl = shader("dtm_blur_panel", PANEL_WGSL);

        let uniform = |label, size| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let slot_stride =
            (device.limits().min_uniform_buffer_offset_alignment as u64).max(PANEL_UNIFORM_BYTES);
        let tile_uniform = uniform("dtm_blur_tile_uniform", 16);
        let blur_uniforms = [
            uniform("dtm_blur_h_uniform", 16),
            uniform("dtm_blur_v_uniform", 16),
        ];
        let panel_uniform = uniform("dtm_blur_panel_uniform", slot_stride * SLOTS);

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("dtm_blur_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        // Tiles: instanced rectangles into the offscreen texture.
        let tile_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("dtm_blur_tile_layout"),
            entries: &[uniform_entry(0, wgpu::ShaderStages::VERTEX, false, 16)],
        });
        let tile_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("dtm_blur_tile_group"),
            layout: &tile_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: tile_uniform.as_entire_binding(),
            }],
        });
        let tile_pipeline = pipeline(
            device,
            "dtm_blur_tiles",
            Some(&tile_layout),
            &tiles_wgsl,
            &[Some(wgpu::VertexBufferLayout {
                array_stride: INSTANCE_BYTES as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Unorm8x4],
            })],
            wgpu::PrimitiveTopology::TriangleStrip,
            OFFSCREEN_FORMAT,
            None,
        );

        // Blur: a full-screen triangle sampling the other texture.
        let blur_layout = texture_layout(device, "dtm_blur_pass_layout", false);
        let blur_pipeline = pipeline(
            device,
            "dtm_blur_pass",
            Some(&blur_layout),
            &blur_wgsl,
            &[],
            wgpu::PrimitiveTopology::TriangleList,
            OFFSCREEN_FORMAT,
            None,
        );

        // Panels: draw the blurred texture into egui's render pass, premultiplied like egui. The
        // blend constant is the window's opacity: the blurred copy covers what is under it in
        // proportion to the panel's coverage, but is itself only that opaque, so a see-through
        // window stays see-through behind the panels.
        let constant_over = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Constant,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        let panel_layout = texture_layout(device, "dtm_blur_panel_layout", true);
        let panel_pipeline = pipeline(
            device,
            "dtm_blur_panel",
            Some(&panel_layout),
            &panel_wgsl,
            &[],
            wgpu::PrimitiveTopology::TriangleList,
            target,
            Some(wgpu::BlendState {
                color: constant_over,
                alpha: constant_over,
            }),
        );

        // Fade: multiplies what is already drawn (colour and alpha) by the blend constant.
        let fade_scale = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::Constant,
            operation: wgpu::BlendOperation::Add,
        };
        let fade_pipeline = pipeline(
            device,
            "dtm_fade",
            None,
            &shader("dtm_fade", FADE_WGSL),
            &[],
            wgpu::PrimitiveTopology::TriangleList,
            target,
            Some(wgpu::BlendState {
                color: fade_scale,
                alpha: fade_scale,
            }),
        );

        let size = [1, 1];
        let targets = [make_target(device, size), make_target(device, size)];
        let (blur_groups, panel_group) = Self::groups(
            device,
            &blur_layout,
            &panel_layout,
            &targets,
            &sampler,
            &blur_uniforms,
            &panel_uniform,
        );
        let instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("dtm_blur_instances"),
            size: (INSTANCE_BYTES * 1024) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            linear_output: target.is_srgb(),
            slot_stride,
            sampler,
            tile_pipeline,
            tile_uniform,
            tile_group,
            blur_pipeline,
            blur_layout,
            blur_uniforms,
            panel_pipeline,
            fade_pipeline,
            panel_layout,
            panel_uniform,
            size,
            targets,
            blur_groups,
            panel_group,
            instances,
            instance_count: 0,
            scene_version: None,
            rendered_frame: None,
        }
    }

    /// Bind groups: blur pass 0 reads texture 0, pass 1 reads texture 1; panels read texture 0.
    fn groups(
        device: &wgpu::Device,
        blur_layout: &wgpu::BindGroupLayout,
        panel_layout: &wgpu::BindGroupLayout,
        targets: &[(wgpu::Texture, wgpu::TextureView); 2],
        sampler: &wgpu::Sampler,
        blur_uniforms: &[wgpu::Buffer; 2],
        panel_uniform: &wgpu::Buffer,
    ) -> ([wgpu::BindGroup; 2], wgpu::BindGroup) {
        let group = |layout, view, uniform: wgpu::BindingResource<'_>| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("dtm_blur_group"),
                layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: uniform,
                    },
                ],
            })
        };
        let blur = [
            group(
                blur_layout,
                &targets[0].1,
                blur_uniforms[0].as_entire_binding(),
            ),
            group(
                blur_layout,
                &targets[1].1,
                blur_uniforms[1].as_entire_binding(),
            ),
        ];
        let panel = group(
            panel_layout,
            &targets[0].1,
            wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: panel_uniform,
                offset: 0,
                size: NonZeroU64::new(PANEL_UNIFORM_BYTES),
            }),
        );
        (blur, panel)
    }

    fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        backdrop: &Backdrop,
    ) {
        // Always the main window's size, whichever window asked for the blur.
        let ppp = backdrop.pixels_per_point;
        let window_px = backdrop.window.size() * ppp;
        let window_px = [
            (window_px.x.round() as u32).max(1),
            (window_px.y.round() as u32).max(1),
        ];
        let blur_px = backdrop.radius * ppp;
        // A strong blur hides detail anyway, so it can run on a smaller texture.
        let scale = if blur_px >= 24.0 {
            4
        } else if blur_px >= 10.0 {
            2
        } else {
            1
        };
        let size = [(window_px[0] / scale).max(1), (window_px[1] / scale).max(1)];
        if size != self.size {
            self.size = size;
            self.targets = [make_target(device, size), make_target(device, size)];
            (self.blur_groups, self.panel_group) = Self::groups(
                device,
                &self.blur_layout,
                &self.panel_layout,
                &self.targets,
                &self.sampler,
                &self.blur_uniforms,
                &self.panel_uniform,
            );
        }

        let scene = &backdrop.scene;
        if self.scene_version != Some(scene.version) {
            self.scene_version = Some(scene.version);
            let bytes = &scene.instances;
            if bytes.len() as u64 > self.instances.size() {
                self.instances = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("dtm_blur_instances"),
                    size: (bytes.len() as u64).next_power_of_two(),
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
            }
            if !bytes.is_empty() {
                queue.write_buffer(&self.instances, 0, bytes);
            }
            self.instance_count = scene.count();
        }

        let screen_pts = [backdrop.window.width(), backdrop.window.height()];
        queue.write_buffer(
            &self.tile_uniform,
            0,
            &f32_bytes(&[screen_pts[0], screen_pts[1], 0.0, 0.0]),
        );
        let sigma = (blur_px / scale as f32 / 2.0).max(0.5);
        let taps = (sigma * 2.5).ceil().min(32.0);
        queue.write_buffer(
            &self.blur_uniforms[0],
            0,
            &f32_bytes(&[1.0 / size[0] as f32, 0.0, sigma, taps]),
        );
        queue.write_buffer(
            &self.blur_uniforms[1],
            0,
            &f32_bytes(&[0.0, 1.0 / size[1] as f32, sigma, taps]),
        );

        // 1. Tiles into texture 0.
        {
            let mut pass = begin(encoder, &self.targets[0].1, "dtm_blur_tiles");
            if self.instance_count > 0 {
                pass.set_pipeline(&self.tile_pipeline);
                pass.set_bind_group(0, &self.tile_group, &[]);
                pass.set_vertex_buffer(
                    0,
                    self.instances
                        .slice(..self.instance_count as u64 * INSTANCE_BYTES as u64),
                );
                pass.draw(0..4, 0..self.instance_count);
            }
        }
        // 2. Horizontal blur, 0 → 1. 3. Vertical blur, 1 → 0.
        for (i, target) in [(0, 1), (1, 0)] {
            let mut pass = begin(encoder, &self.targets[target].1, "dtm_blur_pass");
            pass.set_pipeline(&self.blur_pipeline);
            pass.set_bind_group(0, &self.blur_groups[i], &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

fn begin<'e>(
    encoder: &'e mut wgpu::CommandEncoder,
    view: &'e wgpu::TextureView,
    label: &str,
) -> wgpu::RenderPass<'e> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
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
    })
}

fn make_target(device: &wgpu::Device, size: [u32; 2]) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("dtm_blur_target"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: OFFSCREEN_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

fn uniform_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    dynamic: bool,
    size: u64,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: dynamic,
            min_binding_size: NonZeroU64::new(size),
        },
        count: None,
    }
}

/// Texture, sampler and uniform, all read by the fragment shader.
fn texture_layout(device: &wgpu::Device, label: &str, dynamic: bool) -> wgpu::BindGroupLayout {
    let size = if dynamic { PANEL_UNIFORM_BYTES } else { 16 };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(label),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    multisampled: false,
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            uniform_entry(2, wgpu::ShaderStages::FRAGMENT, dynamic, size),
        ],
    })
}

#[allow(clippy::too_many_arguments)]
fn pipeline(
    device: &wgpu::Device,
    label: &str,
    layout: Option<&wgpu::BindGroupLayout>,
    module: &wgpu::ShaderModule,
    buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
    topology: wgpu::PrimitiveTopology,
    format: wgpu::TextureFormat,
    blend: Option<wgpu::BlendState>,
) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &layout.into_iter().map(Some).collect::<Vec<_>>(),
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs"),
            buffers,
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        primitive: wgpu::PrimitiveState {
            topology,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some("fs"),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn f32_bytes(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

const TILES_WGSL: &str = r#"
struct U { screen_pts: vec2<f32>, pad: vec2<f32> };
@group(0) @binding(0) var<uniform> u: U;

struct VOut { @builtin(position) pos: vec4<f32>, @location(0) color: vec4<f32> };

@vertex
fn vs(@builtin(vertex_index) vi: u32, @location(0) rect: vec4<f32>, @location(1) color: vec4<f32>) -> VOut {
    let corner = vec2<f32>(f32(vi & 1u), f32((vi >> 1u) & 1u));
    let p = mix(rect.xy, rect.zw, corner);
    var o: VOut;
    o.pos = vec4<f32>(p.x / u.screen_pts.x * 2.0 - 1.0, 1.0 - p.y / u.screen_pts.y * 2.0, 0.0, 1.0);
    o.color = color;
    return o;
}

@fragment
fn fs(i: VOut) -> @location(0) vec4<f32> {
    return i.color;
}
"#;

const BLUR_WGSL: &str = r#"
struct U { step: vec2<f32>, sigma: f32, taps: f32 };
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<uniform> u: U;

struct VOut { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> VOut {
    let x = f32((vi << 1u) & 2u);
    let y = f32(vi & 2u);
    var o: VOut;
    o.pos = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
    o.uv = vec2<f32>(x, y);
    return o;
}

@fragment
fn fs(i: VOut) -> @location(0) vec4<f32> {
    var acc = textureSampleLevel(src, samp, i.uv, 0.0);
    var total = 1.0;
    let k = -0.5 / (u.sigma * u.sigma);
    let n = i32(u.taps);
    for (var t = 1; t <= n; t = t + 1) {
        let w = exp(f32(t * t) * k);
        let off = u.step * f32(t);
        acc += (textureSampleLevel(src, samp, i.uv + off, 0.0) + textureSampleLevel(src, samp, i.uv - off, 0.0)) * w;
        total += 2.0 * w;
    }
    return acc / total;
}
"#;

const FADE_WGSL: &str = r#"
@vertex
fn vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let x = f32((vi << 1u) & 2u);
    let y = f32(vi & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}

@fragment
fn fs() -> @location(0) vec4<f32> {
    return vec4<f32>(0.0);
}
"#;

const PANEL_WGSL: &str = r#"
// rect: the shape (pixels of the window drawn to). screen: the main window's size (pixels).
// offset: the drawn window's client origin relative to the main window's (points); inv_ppp: 1 /
// the drawn window's pixels per point; main_ppp: the main window's.
struct U {
    rect: vec4<f32>, screen: vec2<f32>, radius: f32, linear: f32, tint: vec4<f32>,
    offset: vec2<f32>, inv_ppp: f32, main_ppp: f32,
};
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<uniform> u: U;

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let x = f32((vi << 1u) & 2u);
    let y = f32(vi & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    // This pixel's place in the main window, where the blurred texture was rendered.
    let uv = (pos.xy * u.inv_ppp + u.offset) * u.main_ppp / u.screen;
    let over_main = all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0));
    var c = textureSampleLevel(src, samp, clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb;
    // The tint is premultiplied sRGB, like egui's colours.
    var tint = u.tint.rgb;
    if (u.linear > 0.5) {
        c = to_linear(c);
        if (u.tint.a > 0.0) {
            tint = to_linear(tint / u.tint.a) * u.tint.a;
        }
    }
    if (over_main) {
        c = c * (1.0 - u.tint.a) + tint;
    } else if (u.tint.a > 0.0) {
        // Off the main window there's nothing to blur: the tint, solid.
        c = tint / u.tint.a;
    }
    // Rounded-rectangle coverage, anti-aliased over one pixel.
    let center = (u.rect.xy + u.rect.zw) * 0.5;
    let half_size = (u.rect.zw - u.rect.xy) * 0.5;
    let q = abs(pos.xy - center) - half_size + vec2<f32>(u.radius);
    let d = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - u.radius;
    let cover = clamp(0.5 - d, 0.0, 1.0);
    return vec4<f32>(c * cover, cover);
}
"#;
