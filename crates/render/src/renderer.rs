//! Draws frames into any texture, on or off screen. Must keep working on WebGL2, so no compute
//! or storage buffers.

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec2, Vec3, Vec4, vec2, vec4};
use wgpu::util::DeviceExt;

use crate::{
    biomes,
    decor::Decorations,
    feeds::{FeedView, MAX_FEEDS, MAX_PANES},
    look::{Dither, Grid, Pattern},
    mesh::{self, Vertex},
    msaa, noise,
    passages::Uncovered,
    picture::{Picture, Unseen},
    scene::{Instance, Light, MAX_FRAMES, MAX_LIGHTS, VIEW_DISTANCE},
    vision,
};

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Distances and dust. Every browser can draw to this.
const SMALL_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Holds colours as they look on screen, whatever the screen itself wants.
const SCENE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Dust is blurry and expensive, so it is drawn at about this height however big the screen is.
const DUST_HEIGHT: u32 = 400;

const VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 3] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 7 => Float32];
const INSTANCE_ATTRIBUTES: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x3, 6 => Float32x4, 8 => Float32x4];

/// Matches `Globals` in `common.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    view_proj: Mat4,
    inverse_view_proj: Mat4,
    camera: Vec4,
    viewer: Vec4,
    params: Vec4,
    hull: Vec4,
    hull_place: Vec4,
    base: Vec4,
    output: Vec4,
    outside: Vec4,
    unseen: Vec4,
    clip: Vec4,
    feed: Vec4,
    panes: [Vec4; MAX_PANES],
    pane_feeds: [Vec4; MAX_PANES],
    lamps: [GpuLight; MAX_LIGHTS],
    ceiling_lights: [GpuLight; MAX_LIGHTS],
    frames: [GpuFrame; MAX_FRAMES],
    doors: [GpuDoor; MAX_UNCOVERED],
}

/// How many doors in sight the shaders know. Those further away can be partly covered. Must match `common.wgsl`.
const MAX_UNCOVERED: usize = 16;

/// Unused ones have no height.
#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct GpuDoor {
    shape: Vec4,
    at: Vec4,
}

fn gpu_doors(doors: &[Uncovered]) -> [GpuDoor; MAX_UNCOVERED] {
    let mut all = [GpuDoor::default(); MAX_UNCOVERED];
    for (slot, Uncovered { shape, height, shown }) in all.iter_mut().zip(doors) {
        slot.shape = vec4(shape.along.x, shape.along.y, shape.half.x, shape.half.y);
        slot.at = vec4(shape.middle.x, shape.middle.y, *height, *shown);
    }
    all
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct GpuFrame {
    pos: Vec4,
    turn: Vec4,
}

/// Position, and cosine and sine of the heading.
fn gpu_place(frame: &sim::Frame) -> Vec4 {
    vec4(frame.pos.x, frame.pos.y, frame.heading.cos(), frame.heading.sin())
}

/// Lights with no range are unused.
#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct GpuLight {
    pos_range: Vec4,
    color: Vec4,
}

fn gpu_lights(lights: &[Light]) -> [GpuLight; MAX_LIGHTS] {
    let mut all = [GpuLight::default(); MAX_LIGHTS];
    for (slot, light) in all.iter_mut().zip(lights) {
        slot.pos_range = light.pos.extend(light.range);
        // Like all colours, these are written as they look on screen.
        slot.color = light.color.max(Vec3::ZERO).powf(2.2).extend(light.turn);
    }
    all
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

/// Matches `Post` in `post.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Post {
    scene: Vec4,
    anchor: Vec4,
    dither: Vec4,
    first: Vec4,
    second: Vec4,
    dark: Vec4,
    middle: Vec4,
    bright: Vec4,
    unseen: Vec4,
    grid: Vec4,
    feeds: Vec4,
}

/// Something with smooth edges, drawn with several samples for each pixel if there is MSAA.
struct Smooth {
    /// `None` without MSAA: then it is drawn straight into `flat`.
    samples: Option<wgpu::TextureView>,
    /// The finished one, for reading.
    flat: wgpu::TextureView,
}

impl Smooth {
    fn attachment(&self, clear: wgpu::Color) -> wgpu::RenderPassColorAttachment<'_> {
        match &self.samples {
            Some(samples) => attachment(samples, Some(&self.flat), clear),
            None => attachment(&self.flat, None, clear),
        }
    }
}

/// Everything that depends on the size of the scene, which has fewer pixels than the screen if they
/// are meant to be large.
struct Targets {
    grid: Grid,
    color: Smooth,
    /// Where things are and if they are seen, for the effects.
    facts: Smooth,
    post_input: wgpu::BindGroup,
    depth: wgpu::TextureView,
    /// How far away the outside is, for the dust. Low resolution, like the next two.
    distances: wgpu::TextureView,
    distances_depth: wgpu::TextureView,
    dust: wgpu::TextureView,
    dust_input: wgpu::BindGroup,
    dust_output: wgpu::BindGroup,
    /// What is on the displays. Only if the scene is less sharp than the screen.
    screens: Option<Smooth>,
}

impl Targets {
    fn new(
        device: &wgpu::Device,
        grid: Grid,
        samples: u32,
        dust: &DustResources,
        post_layout: &wgpu::BindGroupLayout,
        post: &wgpu::Buffer,
    ) -> Self {
        let make = |format, size: [u32; 2], sample_count, usage| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("target"),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
                view_formats: &[],
            });
            texture.create_view(&Default::default())
        };
        let size = grid.scene;
        let shrink = size[1].div_ceil(DUST_HEIGHT);
        let small = size.map(|side| side.div_ceil(shrink));
        let unused = wgpu::TextureUsages::empty();
        let read = wgpu::TextureUsages::TEXTURE_BINDING;
        let distances = make(SMALL_FORMAT, small, 1, read);
        let dust_view = make(SMALL_FORMAT, small, 1, read);
        let texture = wgpu::BindingResource::TextureView;
        let smooth = |size| Smooth {
            samples: (samples > 1).then(|| make(SCENE_FORMAT, size, samples, unused)),
            flat: make(SCENE_FORMAT, size, 1, read),
        };
        let (color, facts) = (smooth(size), smooth(size));
        let screens = (!grid.is_sharp()).then(|| smooth(grid.covered()));
        // Textures start out empty.
        let nothing = make(SCENE_FORMAT, [1, 1], 1, read);
        let flat_screens = screens.as_ref().map_or(&nothing, |screens| &screens.flat);
        let post_input = bind(
            device,
            post_layout,
            [
                post.as_entire_binding(),
                wgpu::BindingResource::TextureView(&color.flat),
                wgpu::BindingResource::TextureView(&facts.flat),
                wgpu::BindingResource::TextureView(flat_screens),
            ],
        );
        Self {
            grid,
            screens,
            color,
            facts,
            post_input,
            depth: make(DEPTH_FORMAT, size, samples, unused),
            distances_depth: make(DEPTH_FORMAT, small, 1, unused),
            dust_input: bind(
                device,
                &dust.input_layout,
                [
                    texture(&distances),
                    texture(&dust.noise),
                    wgpu::BindingResource::Sampler(&dust.sampler),
                ],
            ),
            dust_output: bind(
                device,
                &dust.output_layout,
                [
                    texture(&distances),
                    texture(&dust_view),
                    texture(&dust.noise),
                    wgpu::BindingResource::Sampler(&dust.sampler),
                ],
            ),
            distances,
            dust: dust_view,
        }
    }
}

struct DustResources {
    noise: wgpu::TextureView,
    sampler: wgpu::Sampler,
    /// What the dust pass reads.
    input_layout: wgpu::BindGroupLayout,
    /// What the main pass reads.
    output_layout: wgpu::BindGroupLayout,
}

impl DustResources {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let side = noise::SIZE as u32;
        let noise = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("noise"),
                size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: side },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D3,
                format: wgpu::TextureFormat::R8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &noise::cloud_noise(),
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("noise"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let flat = texture_binding(wgpu::TextureViewDimension::D2, false);
        let solid = texture_binding(wgpu::TextureViewDimension::D3, true);
        let filtering = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let input = [flat, solid, filtering];
        let output = [flat, flat, solid, filtering];
        Self {
            noise: noise.create_view(&Default::default()),
            sampler,
            input_layout: bind_layout(device, wgpu::ShaderStages::FRAGMENT, &input),
            output_layout: bind_layout(device, wgpu::ShaderStages::FRAGMENT, &output),
        }
    }
}

fn texture_binding(
    view_dimension: wgpu::TextureViewDimension,
    filterable: bool,
) -> wgpu::BindingType {
    wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable },
        view_dimension,
        multisampled: false,
    }
}

/// Bindings are numbered in order.
fn bind_layout(
    device: &wgpu::Device,
    visibility: wgpu::ShaderStages,
    types: &[wgpu::BindingType],
) -> wgpu::BindGroupLayout {
    let entries: Vec<_> = (0..)
        .zip(types)
        .map(|(binding, ty)| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: *ty,
            count: None,
        })
        .collect();
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &entries,
    })
}

fn bind<const N: usize>(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    resources: [wgpu::BindingResource; N],
) -> wgpu::BindGroup {
    let mut binding = 0..;
    let entries = resources.map(|resource| wgpu::BindGroupEntry {
        binding: binding.next().unwrap_or_default(),
        resource,
    });
    device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout, entries: &entries })
}

/// For drawing what a camera sees.
struct FeedGlobals {
    buffer: wgpu::Buffer,
    /// Like the one of the renderer, but with these globals.
    bind_group: wgpu::BindGroup,
}

/// What differs between the pipelines.
struct Pipeline<'a> {
    label: &'a str,
    layouts: &'a [Option<&'a wgpu::BindGroupLayout>],
    shader: &'a wgpu::ShaderModule,
    vertex: &'a str,
    fragment: &'a str,
    /// Draws instanced meshes, instead of a triangle over the whole screen.
    meshes: bool,
    /// Also draws the insides of meshes, for those with holes.
    hollow: bool,
    /// Covers what is behind it and drawn later.
    covers: bool,
    depth: bool,
    formats: &'a [wgpu::TextureFormat],
    blend: Option<wgpu::BlendState>,
    samples: u32,
}

impl Pipeline<'_> {
    fn create(self, device: &wgpu::Device) -> wgpu::RenderPipeline {
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(self.label),
            bind_group_layouts: self.layouts,
            immediate_size: 0,
        });
        let buffers = [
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
        ];
        // The triangle is as far away as possible, so it only fills the gaps.
        let depth_compare = match self.meshes {
            true => wgpu::CompareFunction::Less,
            false => wgpu::CompareFunction::LessEqual,
        };
        // WebGL2 can't blend them differently.
        let targets: Vec<_> = self
            .formats
            .iter()
            .map(|format| {
                Some(wgpu::ColorTargetState {
                    format: *format,
                    blend: self.blend,
                    write_mask: wgpu::ColorWrites::ALL,
                })
            })
            .collect();
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(self.label),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: self.shader,
                entry_point: Some(self.vertex),
                compilation_options: Default::default(),
                buffers: if self.meshes { &buffers } else { &[] },
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: (self.meshes && !self.hollow).then_some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: self.depth.then(|| wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(self.meshes && self.covers),
                depth_compare: Some(depth_compare),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState { count: self.samples, ..Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: self.shader,
                entry_point: Some(self.fragment),
                compilation_options: Default::default(),
                targets: &targets,
            }),
            multiview_mask: None,
            cache: None,
        })
    }
}

pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    size: [u32; 2],
    /// For each pixel: 4 with MSAA, or 1 without.
    samples: u32,
    targets: Targets,

    globals: wgpu::Buffer,
    visibility: wgpu::Texture,
    /// The ones that are in `visibility` now.
    light_maps: Option<Arc<[f32]>>,
    bind_group: wgpu::BindGroup,
    distance_pipeline: wgpu::RenderPipeline,
    dust_pipeline: wgpu::RenderPipeline,
    background_pipeline: wgpu::RenderPipeline,
    scene_pipeline: wgpu::RenderPipeline,
    hanging_pipeline: wgpu::RenderPipeline,
    /// For the materials on show in debug mode.
    samples_pipeline: wgpu::RenderPipeline,
    /// Like the ones for the scene and walls, but without blending.
    feed_pipelines: [wgpu::RenderPipeline; 2],
    feeds: [FeedGlobals; MAX_FEEDS],
    walls_pipeline: wgpu::RenderPipeline,
    /// By themselves, and through screens.
    street_pipelines: [wgpu::RenderPipeline; 2],
    /// For what is made of other materials: solid things, and those with holes.
    material_pipelines: [wgpu::RenderPipeline; 2],
    material_feed_pipelines: [wgpu::RenderPipeline; 2],
    screens_pipeline: wgpu::RenderPipeline,
    post_pipeline: wgpu::RenderPipeline,
    post_layout: wgpu::BindGroupLayout,
    post: wgpu::Buffer,
    dust: DustResources,

    cube: Mesh,
    cylinder: Mesh,
    sphere: Mesh,
    wall: Mesh,
    wedge: Mesh,
    solid_cubes: DynamicBuffer,
    street_cubes: DynamicBuffer,
    street_cylinders: DynamicBuffer,
    street_wedges: DynamicBuffer,
    decorations: DynamicBuffer,
    round_decorations: DynamicBuffer,
    /// Boxes and cylinders.
    hanging: [DynamicBuffer; 2],
    /// What is in all of them.
    shown_decorations: Arc<Decorations>,
    cubes: DynamicBuffer,
    cylinders: DynamicBuffer,
    screens: DynamicBuffer,
    spheres: DynamicBuffer,
    walls: DynamicBuffer,
    wedges: DynamicBuffer,
    material_walls: DynamicBuffer,
    material_wedges: DynamicBuffer,
}

impl Renderer {
    /// `format` should not be an sRGB one, as egui, which the picture is shown with, blends in gamma space.
    pub fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
        size: [u32; 2],
    ) -> Self {
        let samples = msaa::samples(&device);
        let make_globals = || {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("globals"),
                size: size_of::<Globals>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let globals = make_globals();
        let visibility = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("visibility"),
            // The player's map first, then one for each ceiling light.
            size: maps_size(1 + MAX_LIGHTS),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });

        let uniforms = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let globals_layout = bind_layout(
            &device,
            wgpu::ShaderStages::VERTEX_FRAGMENT,
            &[uniforms, texture_binding(wgpu::TextureViewDimension::D2, false)],
        );
        let maps = visibility.create_view(&Default::default());
        let bind_globals = |globals: &wgpu::Buffer| {
            let maps = wgpu::BindingResource::TextureView(&maps);
            bind(&device, &globals_layout, [globals.as_entire_binding(), maps])
        };
        let bind_group = bind_globals(&globals);
        let feeds = std::array::from_fn(|_| {
            let buffer = make_globals();
            FeedGlobals { bind_group: bind_globals(&buffer), buffer }
        });
        let dust = DustResources::new(&device, &queue);

        let shader = |source: &str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: None,
                source: wgpu::ShaderSource::Wgsl(source.into()),
            })
        };
        let scene_shader = shader(concat!(
            include_str!("common.wgsl"),
            include_str!("materials.wgsl"),
            include_str!("walls.wgsl"),
            include_str!("streets.wgsl"),
            include_str!("scene.wgsl")
        ));
        let dust_shader = shader(concat!(include_str!("common.wgsl"), include_str!("dust.wgsl")));

        let distance_pipeline = Pipeline {
            label: "distance",
            layouts: &[Some(&globals_layout)],
            shader: &scene_shader,
            vertex: "vs_scene",
            fragment: "fs_distance",
            meshes: true,
            hollow: false,
            covers: true,
            depth: true,
            formats: &[SMALL_FORMAT],
            blend: None,
            samples: 1,
        }
        .create(&device);
        let dust_pipeline = Pipeline {
            label: "dust",
            layouts: &[Some(&globals_layout), Some(&dust.input_layout)],
            shader: &dust_shader,
            vertex: "vs_dust",
            fragment: "fs_dust",
            meshes: false,
            hollow: false,
            covers: true,
            depth: false,
            formats: &[SMALL_FORMAT],
            blend: None,
            samples: 1,
        }
        .create(&device);
        let main_layouts = [Some(&globals_layout), Some(&dust.output_layout)];
        let background_pipeline = Pipeline {
            label: "background",
            layouts: &main_layouts,
            shader: &scene_shader,
            vertex: "vs_background",
            fragment: "fs_background",
            meshes: false,
            hollow: false,
            covers: true,
            depth: true,
            formats: &[SCENE_FORMAT; 2],
            blend: None,
            samples,
        }
        .create(&device);
        let scene_pipeline = Pipeline {
            label: "scene",
            layouts: &main_layouts,
            shader: &scene_shader,
            vertex: "vs_scene",
            fragment: "fs_scene",
            meshes: true,
            hollow: false,
            covers: true,
            depth: true,
            formats: &[SCENE_FORMAT; 2],
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            samples,
        }
        .create(&device);

        let hanging_pipeline = Pipeline {
            label: "hanging",
            layouts: &main_layouts,
            shader: &scene_shader,
            vertex: "vs_scene",
            fragment: "fs_scene",
            meshes: true,
            hollow: false,
            covers: false,
            depth: true,
            formats: &[SCENE_FORMAT; 2],
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            samples,
        }
        .create(&device);

        let samples_pipeline = Pipeline {
            label: "samples",
            layouts: &main_layouts,
            shader: &scene_shader,
            vertex: "vs_scene",
            fragment: "fs_sample",
            meshes: true,
            hollow: false,
            covers: true,
            depth: true,
            formats: &[SCENE_FORMAT; 2],
            blend: None,
            samples,
        }
        .create(&device);

        let walls_pipeline = Pipeline {
            label: "walls",
            layouts: &main_layouts,
            shader: &scene_shader,
            vertex: "vs_scene",
            fragment: "fs_scene",
            meshes: true,
            hollow: true,
            covers: true,
            depth: true,
            formats: &[SCENE_FORMAT; 2],
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            samples,
        }
        .create(&device);

        let both = |label, fragment, blend| {
            [false, true].map(|hollow| {
                Pipeline {
                    label,
                    layouts: &main_layouts,
                    shader: &scene_shader,
                    vertex: "vs_scene",
                    fragment,
                    meshes: true,
                    hollow,
                    covers: true,
                    depth: true,
                    formats: &[SCENE_FORMAT; 2],
                    blend,
                    samples,
                }
                .create(&device)
            })
        };
        let feed_pipelines = both("feed", "fs_scene", None);
        let blend = Some(wgpu::BlendState::ALPHA_BLENDING);
        let material_pipelines = both("materials", "fs_material", blend);
        let material_feed_pipelines = both("materials in feed", "fs_material", None);

        let street_pipelines = [blend, None].map(|blend| {
            let [solid, _] = both("streets", "fs_street", blend);
            solid
        });

        let screens_pipeline = Pipeline {
            label: "screens",
            layouts: &[Some(&globals_layout)],
            shader: &scene_shader,
            vertex: "vs_scene",
            fragment: "fs_screens",
            meshes: true,
            hollow: false,
            covers: true,
            depth: false,
            formats: &[SCENE_FORMAT],
            blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            samples,
        }
        .create(&device);

        let post = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("post"),
            size: size_of::<Post>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let flat = texture_binding(wgpu::TextureViewDimension::D2, false);
        let post_layout =
            bind_layout(&device, wgpu::ShaderStages::FRAGMENT, &[uniforms, flat, flat, flat]);
        let post_pipeline = Pipeline {
            label: "post",
            layouts: &[Some(&post_layout)],
            shader: &shader(include_str!("post.wgsl")),
            vertex: "vs_post",
            fragment: "fs_post",
            meshes: false,
            hollow: false,
            covers: true,
            depth: false,
            formats: &[format],
            blend: None,
            samples: 1,
        }
        .create(&device);

        Self {
            targets: Targets::new(
                &device,
                Grid { block: 1, scene: size, cells: size },
                samples,
                &dust,
                &post_layout,
                &post,
            ),
            cube: Mesh::new(&device, mesh::cube()),
            cylinder: Mesh::new(&device, mesh::cylinder()),
            sphere: Mesh::new(&device, mesh::sphere()),
            wall: Mesh::new(&device, mesh::wall()),
            wedge: Mesh::new(&device, mesh::wedge()),
            solid_cubes: DynamicBuffer::new(&device),
            street_cubes: DynamicBuffer::new(&device),
            street_cylinders: DynamicBuffer::new(&device),
            street_wedges: DynamicBuffer::new(&device),
            decorations: DynamicBuffer::new(&device),
            round_decorations: DynamicBuffer::new(&device),
            hanging: [(); 2].map(|_| DynamicBuffer::new(&device)),
            shown_decorations: Arc::default(),
            cubes: DynamicBuffer::new(&device),
            cylinders: DynamicBuffer::new(&device),
            screens: DynamicBuffer::new(&device),
            spheres: DynamicBuffer::new(&device),
            walls: DynamicBuffer::new(&device),
            wedges: DynamicBuffer::new(&device),
            material_walls: DynamicBuffer::new(&device),
            material_wedges: DynamicBuffer::new(&device),
            device,
            queue,
            format,
            size,
            samples,
            globals,
            visibility,
            light_maps: None,
            bind_group,
            distance_pipeline,
            dust_pipeline,
            background_pipeline,
            scene_pipeline,
            hanging_pipeline,
            samples_pipeline,
            feed_pipelines,
            material_pipelines,
            material_feed_pipelines,
            feeds,
            walls_pipeline,
            street_pipelines,
            screens_pipeline,
            post_pipeline,
            post_layout,
            post,
            dust,
        }
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    pub fn size(&self) -> Vec2 {
        vec2(self.size[0] as f32, self.size[1] as f32)
    }

    pub fn resize(&mut self, size: [u32; 2]) {
        self.size = size;
    }

    pub fn render(&mut self, view: &wgpu::TextureView, frame: &Picture) {
        let grid = frame.look.grid(self.size, frame.render_scale);
        if grid != self.targets.grid {
            self.targets = Targets::new(
                &self.device,
                grid,
                self.samples,
                &self.dust,
                &self.post_layout,
                &self.post,
            );
        }
        self.upload(frame);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let targets = &self.targets;
        // What the player sees by themselves, and through every screen. None of them overlap.
        let feeds = &self.feeds[..feed_count(frame)];
        let views =
            || [&self.bind_group].into_iter().chain(feeds.iter().map(|feed| &feed.bind_group));
        {
            // Where nothing is drawn, the distance is as far as possible.
            let color = attachment(&targets.distances, None, wgpu::Color::WHITE);
            let mut pass =
                begin(&mut encoder, "distance", &[Some(color)], Some(&targets.distances_depth));
            pass.set_pipeline(&self.distance_pipeline);
            for globals in views() {
                pass.set_bind_group(0, globals, &[]);
                draw_mesh(&mut pass, &self.cube, &self.solid_cubes);
                draw_mesh(&mut pass, &self.cube, &self.street_cubes);
                draw_mesh(&mut pass, &self.cylinder, &self.street_cylinders);
                draw_mesh(&mut pass, &self.wedge, &self.street_wedges);
                draw_mesh(&mut pass, &self.wall, &self.walls);
                draw_mesh(&mut pass, &self.wedge, &self.wedges);
                draw_mesh(&mut pass, &self.wall, &self.material_walls);
                draw_mesh(&mut pass, &self.wedge, &self.material_wedges);
                draw_mesh(&mut pass, &self.cylinder, &self.cylinders);
            }
        }
        {
            let color = attachment(&targets.dust, None, wgpu::Color::TRANSPARENT);
            let mut pass = begin(&mut encoder, "dust", &[Some(color)], None);
            pass.set_bind_group(1, &targets.dust_input, &[]);
            pass.set_pipeline(&self.dust_pipeline);
            for globals in views() {
                pass.set_bind_group(0, globals, &[]);
                pass.draw(0..3, 0..1);
            }
        }
        {
            let black = wgpu::Color::BLACK;
            let color = targets.color.attachment(black);
            let facts = targets.facts.attachment(black);
            let mut pass =
                begin(&mut encoder, "main", &[Some(color), Some(facts)], Some(&targets.depth));
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_bind_group(1, &targets.dust_output, &[]);
            pass.set_pipeline(&self.background_pipeline);
            pass.draw(0..3, 0..1);
            pass.set_pipeline(&self.walls_pipeline);
            draw_mesh(&mut pass, &self.wall, &self.walls);
            let draw_materials = |pass: &mut wgpu::RenderPass, pipelines: &[_; 2]| {
                let [solid, hollow] = pipelines;
                pass.set_pipeline(hollow);
                draw_mesh(pass, &self.wall, &self.material_walls);
                pass.set_pipeline(solid);
                draw_mesh(pass, &self.wedge, &self.material_wedges);
            };
            draw_materials(&mut pass, &self.material_pipelines);
            pass.set_pipeline(&self.street_pipelines[0]);
            draw_mesh(&mut pass, &self.cube, &self.street_cubes);
            draw_mesh(&mut pass, &self.cylinder, &self.street_cylinders);
            draw_mesh(&mut pass, &self.wedge, &self.street_wedges);
            pass.set_pipeline(&self.scene_pipeline);
            draw_mesh(&mut pass, &self.cube, &self.solid_cubes);
            // Not in the other passes: they are in front of walls and floors, and people hardly
            // see them through screens.
            draw_mesh(&mut pass, &self.cube, &self.decorations);
            draw_mesh(&mut pass, &self.cylinder, &self.round_decorations);
            draw_mesh(&mut pass, &self.wedge, &self.wedges);
            // After floors and walls, but before people, whom it never covers.
            let [boxes, pipes] = &self.hanging;
            pass.set_pipeline(&self.hanging_pipeline);
            draw_mesh(&mut pass, &self.cube, boxes);
            draw_mesh(&mut pass, &self.cylinder, pipes);
            pass.set_pipeline(&self.scene_pipeline);
            if targets.screens.is_none() {
                draw_mesh(&mut pass, &self.cube, &self.screens);
            }
            draw_mesh(&mut pass, &self.cube, &self.cubes);
            draw_mesh(&mut pass, &self.cylinder, &self.cylinders);
            pass.set_pipeline(&self.samples_pipeline);
            draw_mesh(&mut pass, &self.sphere, &self.spheres);
            for feed in feeds {
                let [solid, hollow] = &self.feed_pipelines;
                pass.set_bind_group(0, &feed.bind_group, &[]);
                pass.set_pipeline(&self.background_pipeline);
                pass.draw(0..3, 0..1);
                pass.set_pipeline(hollow);
                draw_mesh(&mut pass, &self.wall, &self.walls);
                draw_materials(&mut pass, &self.material_feed_pipelines);
                pass.set_pipeline(&self.street_pipelines[1]);
                draw_mesh(&mut pass, &self.cube, &self.street_cubes);
                draw_mesh(&mut pass, &self.cylinder, &self.street_cylinders);
                draw_mesh(&mut pass, &self.wedge, &self.street_wedges);
                pass.set_pipeline(solid);
                draw_mesh(&mut pass, &self.cube, &self.solid_cubes);
                draw_mesh(&mut pass, &self.wedge, &self.wedges);
                draw_mesh(&mut pass, &self.cube, &self.cubes);
                draw_mesh(&mut pass, &self.cylinder, &self.cylinders);
            }
        }
        if let Some(screens) = &targets.screens {
            let color = screens.attachment(wgpu::Color::TRANSPARENT);
            let mut pass = begin(&mut encoder, "screens", &[Some(color)], None);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_pipeline(&self.screens_pipeline);
            draw_mesh(&mut pass, &self.cube, &self.screens);
        }
        {
            let color = attachment(view, None, wgpu::Color::BLACK);
            let mut pass = begin(&mut encoder, "post", &[Some(color)], None);
            pass.set_bind_group(0, &targets.post_input, &[]);
            pass.set_pipeline(&self.post_pipeline);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit([encoder.finish()]);
    }

    fn upload(&mut self, frame: &Picture) {
        let size = self.targets.grid.scene.map(|side| side as f32);
        // The last pixels can stick out of the screen. Everything must still be where the HUD and
        // the mouse think it is.
        let covered = self.targets.grid.covered();
        let [x, y] = [0, 1].map(|i| self.size[i] as f32 / covered[i] as f32);
        let view_proj = Mat4::from_translation(Vec3::new(x - 1.0, 1.0 - y, 0.0))
            * Mat4::from_scale(Vec3::new(x, y, 1.0))
            * frame.camera.view_proj;
        self.upload_post(frame, view_proj);
        let views: Vec<FeedView> = frame.scene.feeds[..feed_count(frame)]
            .iter()
            .map(|feed| feed.view(&frame.frames[feed.frame]))
            .collect();
        let panes = views.iter().enumerate().flat_map(|(i, view)| {
            view.panes.iter().map(move |[a, b]| (i as f32, vec4(a.x, a.y, b.x, b.y)))
        });
        let panes: Vec<(f32, Vec4)> = panes.collect();
        let globals = Globals {
            view_proj,
            inverse_view_proj: view_proj.inverse(),
            camera: frame.camera.eye.extend(1.0),
            viewer: vec4(frame.eye.x, frame.eye.y, frame.facing.x, frame.facing.y),
            params: vec4(frame.cos_half_view, frame.time, frame.eye.z, VIEW_DISTANCE),
            hull: vec4(frame.hull.min.x, frame.hull.min.y, frame.hull.max.x, frame.hull.max.y),
            hull_place: gpu_place(&frame.hull_place),
            base: gpu_place(&frame.base),
            output: vec4(
                // `SCENE_FORMAT` doesn't do it.
                1.0,
                size[0],
                size[1],
                f32::from(u8::from(frame.see_all)),
            ),
            outside: vec4(
                frame.background_light,
                biomes::look(frame.biome).scenery as u8 as f32,
                frame.hull_top,
                f32::from(u8::from(frame.full_bright)),
            ),
            unseen: {
                let look = biomes::look(frame.biome);
                let (color, dimmed) = match frame.unseen {
                    Unseen::Flat => (look.unseen, 0.0),
                    Unseen::Dimmed => (look.remembered, 1.0),
                };
                color.powf(2.2).extend(dimmed)
            },
            clip: Vec4::W,
            feed: vec4(panes.len() as f32, -1.0, 0.0, 0.0),
            panes: std::array::from_fn(|i| panes.get(i).map_or(Vec4::ZERO, |(_, ends)| *ends)),
            pane_feeds: std::array::from_fn(|i| {
                panes.get(i).map_or(Vec4::ZERO, |(feed, _)| Vec4::X * *feed)
            }),
            lamps: gpu_lights(&frame.scene.lamps),
            ceiling_lights: gpu_lights(&frame.scene.ceiling_lights),
            doors: gpu_doors(&frame.scene.uncovered),
            frames: {
                let mut frames = [GpuFrame::default(); MAX_FRAMES];
                for (slot, frame) in frames.iter_mut().zip(&frame.frames) {
                    slot.pos = frame.pos.extend(0.0);
                    slot.turn = Vec4::from_array(frame.rotation().to_array());
                }
                frames
            },
        };
        self.queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));
        for (i, (view, feed)) in views.iter().zip(&self.feeds).enumerate() {
            let globals = through_camera(&globals, view, i);
            self.queue.write_buffer(&feed.buffer, 0, bytemuck::bytes_of(&globals));
        }
        self.queue.write_texture(
            self.visibility.as_image_copy(),
            bytemuck::cast_slice(&frame.visibility),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(vision::RAYS as u32 * 4),
                rows_per_image: None,
            },
            maps_size(1),
        );
        let changed =
            !self.light_maps.as_ref().is_some_and(|maps| Arc::ptr_eq(maps, &frame.light_maps));
        if changed {
            let count = (frame.light_maps.len() / vision::RAYS).min(MAX_LIGHTS);
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    origin: wgpu::Origin3d { x: 0, y: 1, z: 0 },
                    ..self.visibility.as_image_copy()
                },
                bytemuck::cast_slice(&frame.light_maps[..count * vision::RAYS]),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(vision::RAYS as u32 * 4),
                    rows_per_image: None,
                },
                maps_size(count),
            );
            self.light_maps = Some(frame.light_maps.clone());
        }
        let (device, queue) = (&self.device, &self.queue);
        self.solid_cubes.write(device, queue, &frame.scene.solid_cubes);
        self.street_cubes.write(device, queue, &frame.scene.street_cubes);
        self.street_cylinders.write(device, queue, &frame.scene.street_cylinders);
        self.street_wedges.write(device, queue, &frame.scene.street_wedges);
        if !Arc::ptr_eq(&self.shown_decorations, &frame.scene.decorations) {
            let Decorations { cubes, cylinders, hanging, drips: _ } = &*frame.scene.decorations;
            self.decorations.write(device, queue, cubes);
            self.round_decorations.write(device, queue, cylinders);
            for (buffer, shapes) in self.hanging.iter_mut().zip(hanging) {
                buffer.write(device, queue, shapes);
            }
            self.shown_decorations = frame.scene.decorations.clone();
        }
        self.cubes.write(device, queue, &frame.scene.cubes);
        self.cylinders.write(device, queue, &frame.scene.cylinders);
        self.screens.write(device, queue, &frame.scene.screens);
        self.spheres.write(device, queue, &frame.scene.spheres);
        self.walls.write(device, queue, &frame.scene.walls);
        self.wedges.write(device, queue, &frame.scene.wedges);
        self.material_walls.write(device, queue, &frame.scene.material_walls);
        self.material_wedges.write(device, queue, &frame.scene.material_wedges);
    }

    /// The style, by how dangerous it is here.
    fn upload_post(&self, frame: &Picture, view_proj: Mat4) {
        let look = &frame.look;
        let strength = look.strength(frame.danger);
        let Grid { block, scene, cells } = self.targets.grid;
        let [size, cells] = [scene, cells].map(|size| size.map(|side| side as f32));
        // Where the middle of what the player stands on is on the screen, at the height of their eyes.
        let middle = view_proj.project_point3(Vec3::new(0.0, 0.0, frame.eye.z));
        let anchor = vec2((middle.x + 1.0) * cells[0], (1.0 - middle.y) * cells[1]) * 0.5;
        // Patterns repeat, and large numbers would make them imprecise.
        let anchor = anchor.round().rem_euclid(Vec2::splat(1000.0));
        let colors = look.palette.colors(frame.biome);
        let post = Post {
            scene: vec4(size[0], size[1], block as f32, f32::from(u8::from(self.format.is_srgb()))),
            anchor: vec4(anchor.x, anchor.y, frame.time, 0.0),
            dither: vec4(
                if look.dither == Dither::Everything { strength } else { 0.0 },
                if look.dither == Dither::Off { 0.0 } else { 1.0 },
                match look.pattern {
                    Pattern::Grid => 0.0,
                    Pattern::Lines => 1.0,
                    Pattern::Noise => 2.0,
                },
                look.shades.round(),
            ),
            first: vec4(
                look.tint * strength,
                look.contrast * frame.danger,
                look.outline * strength,
                look.glow * strength,
            ),
            second: vec4(
                look.grain * strength,
                look.scanlines * strength,
                look.fringe * frame.danger,
                look.vignette * strength,
            ),
            dark: colors.dark.extend(0.0),
            middle: colors.middle.extend(0.0),
            bright: colors.bright.extend(0.0),
            unseen: colors.unseen.extend(0.0),
            grid: vec4(cells[0], cells[1], 0.0, 0.0),
            feeds: {
                let feeds = &frame.scene.feeds;
                let quality = |i: usize| feeds.get(i).map_or(1.0, |feed| feed.quality);
                Vec4::from_array(std::array::from_fn(quality))
            },
        };
        self.queue.write_buffer(&self.post, 0, bytemuck::bytes_of(&post));
    }
}

/// Those who see everything look past the screens.
fn feed_count(frame: &Picture) -> usize {
    if frame.see_all { 0 } else { frame.scene.feeds.len().min(MAX_FEEDS) }
}

/// The same picture, but with everything around a camera where its screen is. The globals are in the
/// space where nothing moved, so the player and the screens are at the camera there.
fn through_camera(player: &Globals, view: &FeedView, number: usize) -> Globals {
    let view_proj = player.view_proj * view.to_screen;
    let to_camera = view.to_screen.inverse();
    let at = |p: Vec3| to_camera.transform_point3(p);
    let flat = |x: f32, y: f32| at(Vec3::new(x, y, 0.0)).truncate();
    let eye = at(Vec3::new(player.viewer.x, player.viewer.y, player.params.z));
    let facing = to_camera.transform_vector3(Vec3::new(player.viewer.z, player.viewer.w, 0.0));
    Globals {
        view_proj,
        inverse_view_proj: view_proj.inverse(),
        camera: at(player.camera.truncate()).extend(1.0),
        viewer: vec4(eye.x, eye.y, facing.x, facing.y),
        params: player.params.with_z(eye.z),
        // The camera sees everything.
        output: player.output.with_w(1.0),
        clip: view.plane,
        feed: vec4(player.feed.x, number as f32, -view.turn, 0.0),
        panes: player.panes.map(|pane| {
            let (a, b) = (flat(pane.x, pane.y), flat(pane.z, pane.w));
            vec4(a.x, a.y, b.x, b.y)
        }),
        ..*player
    }
}

fn maps_size(count: usize) -> wgpu::Extent3d {
    wgpu::Extent3d { width: vision::RAYS as u32, height: count as u32, depth_or_array_layers: 1 }
}

/// Draws to `view`, keeping only the resolved result if there is one.
fn attachment<'a>(
    view: &'a wgpu::TextureView,
    resolve_target: Option<&'a wgpu::TextureView>,
    clear: wgpu::Color,
) -> wgpu::RenderPassColorAttachment<'a> {
    let store = match resolve_target {
        Some(_) => wgpu::StoreOp::Discard,
        None => wgpu::StoreOp::Store,
    };
    wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target,
        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store },
    }
}

fn begin<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    label: &str,
    colors: &[Option<wgpu::RenderPassColorAttachment>],
    depth: Option<&wgpu::TextureView>,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: colors,
        depth_stencil_attachment: depth.map(|view| wgpu::RenderPassDepthStencilAttachment {
            view,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Discard,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    })
}

fn draw_mesh(pass: &mut wgpu::RenderPass, mesh: &Mesh, instances: &DynamicBuffer) {
    pass.set_vertex_buffer(0, mesh.vertices.slice(..));
    pass.set_vertex_buffer(1, instances.buffer.slice(..));
    pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint16);
    pass.draw_indexed(0..mesh.index_count, 0, 0..instances.count);
}
