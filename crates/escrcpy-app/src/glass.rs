use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bytemuck::{Pod, Zeroable};
use iced::widget::shader::{self, Pipeline, Primitive, Program};
use iced::widget::{container, stack};
use iced::{Background, Color, Element, Gradient, Length, Rectangle, gradient, mouse};
use iced::wgpu;

use crate::theme::ApplePalette;

pub const LIQUID_GLASS_WGSL: &str = include_str!("shaders/liquid_glass.wgsl");

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct LiquidGlassUniforms {
    pub bounds_size: [f32; 2],
    pub corner_radius: f32,
    pub rim_band_px: f32,
    pub refraction_shift_px: f32,
    pub blur_radius_px: f32,
    pub rim_strength: f32,
    pub sheen_strength: f32,
    pub tint_rgba: [f32; 4],
    pub dimming_alpha: f32,
    pub mode_flags: u32,
    pub time_sec: f32,
    pub extend_mirrored: f32,
    pub ambient_colors: [[f32; 4]; 3],
}

const _: () = assert!(std::mem::size_of::<LiquidGlassUniforms>() == 112);

#[derive(Debug, Clone, Copy)]
pub struct LiquidGlassSpec {
    pub palette: ApplePalette,
    pub is_clear: bool,
    pub corner_radius: f32,
    pub rim_band_px: f32,
    pub refraction_shift_px: f32,
    pub blur_radius_px: f32,
    pub extend_mirrored: bool,
    pub time_sec: f32,
}

impl LiquidGlassSpec {
    pub fn regular(palette: ApplePalette, corner_radius: f32, time_sec: f32) -> Self {
        Self {
            palette,
            is_clear: false,
            corner_radius,
            rim_band_px: (corner_radius * 0.65).clamp(8.0, 20.0),
            refraction_shift_px: 8.5,
            blur_radius_px: 12.0,
            extend_mirrored: false,
            time_sec,
        }
    }

    pub fn sidebar(palette: ApplePalette, time_sec: f32) -> Self {
        Self {
            palette,
            is_clear: false,
            corner_radius: 0.0,
            rim_band_px: 14.0,
            refraction_shift_px: 7.0,
            blur_radius_px: 16.0,
            extend_mirrored: true,
            time_sec,
        }
    }

    pub fn clear_capsule(palette: ApplePalette, corner_radius: f32, time_sec: f32) -> Self {
        Self {
            palette,
            is_clear: true,
            corner_radius,
            rim_band_px: (corner_radius * 0.55).clamp(8.0, 18.0),
            refraction_shift_px: 10.0,
            blur_radius_px: 2.5,
            extend_mirrored: false,
            time_sec,
        }
    }

    pub fn to_uniforms(&self, width: f32, height: f32) -> LiquidGlassUniforms {
        let app = self.palette.appearance;
        let mut flags = 0u32;
        if app.is_dark {
            flags |= 1 << 0;
        }
        if self.is_clear {
            flags |= 1 << 1;
        }
        if app.reduce_transparency {
            flags |= 1 << 2;
        }
        if app.reduce_motion {
            flags |= 1 << 3;
        }
        if app.increase_contrast {
            flags |= 1 << 4;
        }

        LiquidGlassUniforms {
            bounds_size: [width.max(1.0), height.max(1.0)],
            corner_radius: self.corner_radius,
            rim_band_px: self.rim_band_px,
            refraction_shift_px: if app.reduce_transparency {
                0.0
            } else {
                self.refraction_shift_px
            },
            blur_radius_px: if app.reduce_transparency {
                0.0
            } else {
                self.blur_radius_px
            },
            rim_strength: self.palette.rim_strength,
            sheen_strength: self.palette.sheen_strength,
            tint_rgba: self.palette.glass_tint_rgba(self.is_clear),
            dimming_alpha: if self.is_clear {
                self.palette.clear_dimming_alpha
            } else {
                0.0
            },
            mode_flags: flags,
            time_sec: if app.reduce_motion { 0.0 } else { self.time_sec },
            extend_mirrored: if self.extend_mirrored { 1.0 } else { 0.0 },
            ambient_colors: self.palette.ambient_colors,
        }
    }
}

#[derive(Debug)]
struct UniformSlot {
    buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

pub struct LiquidGlassPipeline {
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    ambient_view: wgpu::TextureView,
    ambient_sampler: wgpu::Sampler,
    slots: Vec<UniformSlot>,
    cursor: usize,
}

impl LiquidGlassPipeline {
    fn create_slot(&self, device: &wgpu::Device) -> UniformSlot {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("escrcpy.liquid_glass.uniforms"),
            size: std::mem::size_of::<LiquidGlassUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("escrcpy.liquid_glass.bind_group"),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&self.ambient_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.ambient_sampler),
                },
            ],
        });
        UniformSlot { buffer, bind_group }
    }
}

impl Pipeline for LiquidGlassPipeline {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("escrcpy.liquid_glass.shader"),
            source: wgpu::ShaderSource::Wgsl(LIQUID_GLASS_WGSL.into()),
        });

        // Deterministic cached offscreen ambient texture (128x128 RGBA8)
        const TEX_W: u32 = 128;
        const TEX_H: u32 = 128;
        let tex_bytes = generate_ambient_field_rgba8(TEX_W, TEX_H);
        let ambient_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("escrcpy.liquid_glass.ambient_tex"),
            size: wgpu::Extent3d {
                width: TEX_W,
                height: TEX_H,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &ambient_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &tex_bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(TEX_W * 4),
                rows_per_image: Some(TEX_H),
            },
            wgpu::Extent3d {
                width: TEX_W,
                height: TEX_H,
                depth_or_array_layers: 1,
            },
        );
        let ambient_view = ambient_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let ambient_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("escrcpy.liquid_glass.sampler"),
            address_mode_u: wgpu::AddressMode::MirrorRepeat,
            address_mode_v: wgpu::AddressMode::MirrorRepeat,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("escrcpy.liquid_glass.bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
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

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("escrcpy.liquid_glass.pipeline_layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("escrcpy.liquid_glass.pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        Self {
            pipeline,
            bind_group_layout,
            ambient_view,
            ambient_sampler,
            slots: Vec::with_capacity(8),
            cursor: 0,
        }
    }

    fn trim(&mut self) {
        self.cursor = 0;
    }
}

#[derive(Debug)]
pub struct LiquidGlassPrimitive {
    spec: LiquidGlassSpec,
    slot: Arc<AtomicUsize>,
}

impl Primitive for LiquidGlassPrimitive {
    type Pipeline = LiquidGlassPipeline;

    fn prepare(
        &self,
        pipeline: &mut Self::Pipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        _viewport: &shader::Viewport,
    ) {
        let idx = pipeline.cursor;
        pipeline.cursor += 1;
        if idx >= pipeline.slots.len() {
            let slot = pipeline.create_slot(device);
            pipeline.slots.push(slot);
        }
        self.slot.store(idx, Ordering::Relaxed);

        let uniforms = self.spec.to_uniforms(bounds.width, bounds.height);
        queue.write_buffer(
            &pipeline.slots[idx].buffer,
            0,
            bytemuck::bytes_of(&uniforms),
        );
    }

    fn draw(&self, pipeline: &Self::Pipeline, render_pass: &mut wgpu::RenderPass<'_>) -> bool {
        let idx = self.slot.load(Ordering::Relaxed);
        let Some(slot) = pipeline.slots.get(idx) else {
            return false;
        };
        render_pass.set_pipeline(&pipeline.pipeline);
        render_pass.set_bind_group(0, &slot.bind_group, &[]);
        render_pass.draw(0..6, 0..1);
        true
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LiquidGlassProgram {
    pub spec: LiquidGlassSpec,
}

impl<Message> Program<Message> for LiquidGlassProgram {
    type State = ();
    type Primitive = LiquidGlassPrimitive;

    fn draw(
        &self,
        _state: &Self::State,
        _cursor: mouse::Cursor,
        _bounds: Rectangle,
    ) -> Self::Primitive {
        LiquidGlassPrimitive {
            spec: self.spec,
            slot: Arc::new(AtomicUsize::new(0)),
        }
    }
}

/// Functional-layer Liquid Glass chrome wrapper: renders WGSL Liquid Glass shader behind `content`.
pub fn glass_panel<'a, Message: 'a>(
    spec: LiquidGlassSpec,
    width: impl Into<Length>,
    height: impl Into<Length>,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    let w = width.into();
    let h = height.into();
    let bg_shader = shader::Shader::new(LiquidGlassProgram { spec })
        .width(Length::Fill)
        .height(Length::Fill);
    container(stack![
        bg_shader,
        container(content).width(Length::Fill).height(Length::Fill)
    ])
    .width(w)
    .height(h)
    .into()
}

/// Scroll-edge effect directly beneath a Liquid Glass toolbar so scrolling content dissolves gently.
pub fn scroll_edge_fade<'a, Message: 'a>(p: ApplePalette) -> Element<'a, Message> {
    let top = Color {
        a: if p.appearance.reduce_transparency {
            1.0
        } else {
            0.88
        },
        ..p.grouped_ground
    };
    let mid = Color {
        a: 0.32,
        ..p.grouped_ground
    };
    let bottom = Color {
        a: 0.0,
        ..p.grouped_ground
    };
    let grad = gradient::Linear::new(std::f32::consts::PI)
        .add_stop(0.0, top)
        .add_stop(0.45, mid)
        .add_stop(1.0, bottom);
    container(iced::widget::space::horizontal())
        .width(Length::Fill)
        .height(Length::Fixed(16.0))
        .style(move |_| container::Style {
            background: Some(Background::Gradient(Gradient::Linear(grad))),
            ..Default::default()
        })
        .into()
}

/// Generates a deterministic 128x128 multi-stop soft ambient texture so Liquid Glass always has
/// rich smooth colour gradients to refract and blur.
fn generate_ambient_field_rgba8(w: u32, h: u32) -> Vec<u8> {
    let mut buf = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let v = y as f32 / (h.max(1) as f32);
        for x in 0..w {
            let u = x as f32 / (w.max(1) as f32);
            let wave1 = (u * std::f32::consts::PI * 1.4 + v * 2.1).sin() * 0.5 + 0.5;
            let wave2 = (v * std::f32::consts::PI * 1.7 - u * 1.6).cos() * 0.5 + 0.5;
            let r = (0.40 + 0.38 * wave1 + 0.14 * (1.0 - v)).clamp(0.0, 1.0);
            let g = (0.52 + 0.28 * wave2 + 0.12 * u).clamp(0.0, 1.0);
            let b = (0.68 + 0.26 * (1.0 - wave1 * 0.5)).clamp(0.0, 1.0);
            buf.push((r * 255.0) as u8);
            buf.push((g * 255.0) as u8);
            buf.push((b * 255.0) as u8);
            buf.push(255);
        }
    }
    buf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wgsl_liquid_glass_shader_parses_and_validates_with_naga() {
        let module = naga::front::wgsl::parse_str(LIQUID_GLASS_WGSL)
            .expect("liquid_glass.wgsl must parse cleanly");
        let mut validator = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        );
        let info = validator
            .validate(&module)
            .expect("liquid_glass.wgsl must pass naga validation");
        let _ = info.get_entry_point(0);
        let _ = info.get_entry_point(1);
    }
}
