//! The wgpu renderer. Must keep working on WebGL2, so no compute or storage buffers.

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec2, Vec4, vec2, vec4};
use wgpu::util::DeviceExt;
use winit::window::Window;

use crate::{
    game::Frame,
    mesh::{self, Vertex},
    scene::{EYE_HEIGHT, Instance, VIEW_DISTANCE},
    vision,
};

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SAMPLES: u32 = 4;

const VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 2] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3];
const INSTANCE_ATTRIBUTES: [wgpu::VertexAttribute; 3] =
    wgpu::vertex_attr_array![2 => Float32x4, 3 => Float32x4, 4 => Float32x4];

/// Matches `Globals` in `scene.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    view_proj: Mat4,
    camera: Vec4,
    viewer: Vec4,
    params: Vec4,
    output: Vec4,
}

struct Mesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
}

impl Mesh {
    fn new(device: &wgpu::Device, (vertices, indices): (Vec<Vertex>, Vec<u16>)) -> Self {
        let buffer = |contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("mesh"),
                contents,
                usage,
            })
        };
        Self {
            vertices: buffer(bytemuck::cast_slice(&vertices), wgpu::BufferUsages::VERTEX),
            indices: buffer(bytemuck::cast_slice(&indices), wgpu::BufferUsages::INDEX),
            index_count: indices.len() as u32,
        }
    }
}

/// A vertex buffer rewritten every frame, which grows when needed.
struct DynamicBuffer {
    buffer: wgpu::Buffer,
    count: u32,
}

impl DynamicBuffer {
    fn new(device: &wgpu::Device) -> Self {
        Self { buffer: Self::allocate(device, 4096), count: 0 }
    }

    fn allocate(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("dynamic"),
            size,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn write<T: Pod>(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, items: &[T]) {
        let bytes: &[u8] = bytemuck::cast_slice(items);
        if bytes.len() as u64 > self.buffer.size() {
            self.buffer = Self::allocate(device, (bytes.len() as u64).next_power_of_two());
        }
        queue.write_buffer(&self.buffer, 0, bytes);
        self.count = items.len() as u32;
    }
}

struct Targets {
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
}

impl Targets {
    fn new(device: &wgpu::Device, config: &wgpu::SurfaceConfiguration) -> Self {
        let make = |format| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("multisampled target"),
                size: wgpu::Extent3d {
                    width: config.width,
                    height: config.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: SAMPLES,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            texture.create_view(&Default::default())
        };
        Self { color: make(config.format), depth: make(DEPTH_FORMAT) }
    }
}

/// One frame of egui output, ready to draw.
pub struct UiFrame {
    pub primitives: Vec<egui::ClippedPrimitive>,
    pub textures: egui::TexturesDelta,
    pub pixels_per_point: f32,
}

pub struct Gpu {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    max_size: u32,
    targets: Targets,

    globals: wgpu::Buffer,
    visibility: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    scene_pipeline: wgpu::RenderPipeline,

    cube: Mesh,
    cylinder: Mesh,
    solid_cubes: DynamicBuffer,
    cubes: DynamicBuffer,
    cylinders: DynamicBuffer,
    egui: egui_wgpu::Renderer,
}

impl Gpu {
    pub async fn new(window: Arc<Window>) -> Self {
        // Falls back to WebGL2 in browsers without a usable WebGPU.
        let instance = wgpu::util::new_instance_with_webgpu_detection(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        )
        .await;
        let surface = instance.create_surface(window.clone()).expect("create surface");
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await
            .expect("no usable GPU found");
        log::info!("GPU: {:?}", adapter.get_info());

        let limits = if cfg!(target_arch = "wasm32") {
            wgpu::Limits::downlevel_webgl2_defaults()
        } else {
            wgpu::Limits::default()
        };
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: limits.using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .expect("create device");
        let max_size = device.limits().max_texture_dimension_2d;

        let size = window.inner_size();
        let mut config = surface
            .get_default_config(
                &adapter,
                size.width.clamp(1, max_size),
                size.height.clamp(1, max_size),
            )
            .expect("surface is supported by the adapter");
        config.present_mode = wgpu::PresentMode::AutoVsync;
        let formats = surface.get_capabilities(&adapter).formats;
        // egui blends in gamma space, so it wants a format without automatic sRGB conversion.
        if let Some(format) = formats.iter().find(|f| !f.is_srgb()) {
            config.format = *format;
        }
        surface.configure(&device, &config);

        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let visibility = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("visibility"),
            size: visibility_size(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });

        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globals"),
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
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals"),
            layout: &bind_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        &visibility.create_view(&Default::default()),
                    ),
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::include_wgsl!("scene.wgsl"));

        let scene_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("scene"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_scene"),
                compilation_options: Default::default(),
                buffers: &[
                    Some(wgpu::VertexBufferLayout {
                        array_stride: size_of::<Vertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &VERTEX_ATTRIBUTES,
                    }),
                    Some(wgpu::VertexBufferLayout {
                        array_stride: size_of::<Instance>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &INSTANCE_ATTRIBUTES,
                    }),
                ],
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState { count: SAMPLES, ..Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_scene"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: config.format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        Self {
            targets: Targets::new(&device, &config),
            cube: Mesh::new(&device, mesh::cube()),
            cylinder: Mesh::new(&device, mesh::cylinder()),
            solid_cubes: DynamicBuffer::new(&device),
            cubes: DynamicBuffer::new(&device),
            cylinders: DynamicBuffer::new(&device),
            egui: egui_wgpu::Renderer::new(&device, config.format, Default::default()),
            window,
            surface,
            device,
            queue,
            config,
            max_size,
            globals,
            visibility,
            bind_group,
            scene_pipeline,
        }
    }

    pub fn size(&self) -> Vec2 {
        vec2(self.config.width as f32, self.config.height as f32)
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return; // minimised
        }
        self.config.width = width.min(self.max_size);
        self.config.height = height.min(self.max_size);
        self.surface.configure(&self.device, &self.config);
        self.targets = Targets::new(&self.device, &self.config);
    }

    pub fn render(&mut self, frame: &Frame, ui: &mut UiFrame) {
        // Texture changes only arrive once, so apply them even if this frame can't be drawn.
        for (id, images) in ui.textures.set.drain() {
            for image in &images {
                self.egui.update_texture(&self.device, &self.queue, id, image);
            }
        }
        self.draw(frame, ui);
        for id in ui.textures.free.drain() {
            self.egui.free_texture(&id);
        }
    }

    fn draw(&mut self, frame: &Frame, ui: &UiFrame) {
        use wgpu::CurrentSurfaceTexture::*;
        let output = match self.surface.get_current_texture() {
            Success(texture) | Suboptimal(texture) => texture,
            Outdated | Lost => {
                self.surface.configure(&self.device, &self.config);
                return;
            }
            Timeout | Occluded => return,
            Validation => {
                log::error!("could not get a surface texture");
                return;
            }
        };
        self.upload(frame);

        let view = output.texture.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.targets.color,
                    depth_slice: None,
                    resolve_target: Some(&view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.targets.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_pipeline(&self.scene_pipeline);
            for (mesh, instances) in [
                (&self.cube, &self.solid_cubes),
                (&self.cube, &self.cubes),
                (&self.cylinder, &self.cylinders),
            ] {
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.set_vertex_buffer(1, instances.buffer.slice(..));
                pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint16);
                pass.draw_indexed(0..mesh.index_count, 0, 0..instances.count);
            }
        }
        self.render_ui(&mut encoder, &view, ui);
        self.queue.submit([encoder.finish()]);
        self.window.pre_present_notify();
        self.queue.present(output);
    }

    fn render_ui(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        ui: &UiFrame,
    ) {
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point: ui.pixels_per_point,
        };
        // Only paint callbacks produce extra command buffers, and we have none.
        self.egui.update_buffers(&self.device, &self.queue, encoder, &ui.primitives, &screen);
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("egui"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        self.egui.render(&mut pass.forget_lifetime(), &ui.primitives, &screen);
    }

    pub fn max_texture_side(&self) -> usize {
        self.max_size as usize
    }

    fn upload(&mut self, frame: &Frame) {
        let encode_srgb = if self.config.format.is_srgb() { 0.0 } else { 1.0 };
        let globals = Globals {
            view_proj: frame.camera.view_proj,
            camera: frame.camera.eye.extend(1.0),
            viewer: vec4(frame.eye.x, frame.eye.y, frame.facing.x, frame.facing.y),
            params: vec4(vision::HALF_CONE.cos(), frame.reveal, EYE_HEIGHT, VIEW_DISTANCE),
            output: vec4(encode_srgb, 0.0, 0.0, 0.0),
        };
        self.queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));
        self.queue.write_texture(
            self.visibility.as_image_copy(),
            bytemuck::cast_slice(&frame.visibility),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(vision::RAYS as u32 * 4),
                rows_per_image: None,
            },
            visibility_size(),
        );
        let (device, queue) = (&self.device, &self.queue);
        self.solid_cubes.write(device, queue, &frame.scene.solid_cubes);
        self.cubes.write(device, queue, &frame.scene.cubes);
        self.cylinders.write(device, queue, &frame.scene.cylinders);
    }
}

fn visibility_size() -> wgpu::Extent3d {
    wgpu::Extent3d { width: vision::RAYS as u32, height: 1, depth_or_array_layers: 1 }
}
