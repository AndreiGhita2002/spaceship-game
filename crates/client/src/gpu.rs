//! Connects the renderer to a window.

use std::sync::Arc;

use glam::Vec2;
use winit::window::Window;

use crate::{picture::Picture, renderer::Renderer};

/// One frame of egui output, ready to draw.
pub struct UiFrame {
    pub primitives: Vec<egui::ClippedPrimitive>,
    pub textures: egui::TexturesDelta,
    pub pixels_per_point: f32,
}

/// Draws the HUD over the picture.
pub struct Overlay(egui_wgpu::Renderer);

impl Overlay {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        Self(egui_wgpu::Renderer::new(device, format, Default::default()))
    }

    /// `view` is `None` when there is nothing to draw on this frame.
    pub fn render(
        &mut self,
        renderer: &Renderer,
        view: Option<&wgpu::TextureView>,
        ui: &mut UiFrame,
    ) {
        let (device, queue) = (renderer.device(), renderer.queue());
        // Texture changes only arrive once, so apply them even if this frame can't be drawn.
        for (id, images) in ui.textures.set.drain() {
            for image in &images {
                self.0.update_texture(device, queue, id, image);
            }
        }
        if let Some(view) = view {
            self.draw(renderer, view, ui);
        }
        for id in ui.textures.free.drain() {
            self.0.free_texture(&id);
        }
    }

    fn draw(&mut self, renderer: &Renderer, view: &wgpu::TextureView, ui: &UiFrame) {
        let (device, queue) = (renderer.device(), renderer.queue());
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: renderer.size().to_array().map(|side| side as u32),
            pixels_per_point: ui.pixels_per_point,
        };
        let mut encoder = device.create_command_encoder(&Default::default());
        // Only paint callbacks produce extra command buffers, and we have none.
        self.0.update_buffers(device, queue, &mut encoder, &ui.primitives, &screen);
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
        self.0.render(&mut pass.forget_lifetime(), &ui.primitives, &screen);
        queue.submit([encoder.finish()]);
    }
}

pub struct Gpu {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    max_size: u32,
    renderer: Renderer,
    overlay: Overlay,
}

impl Gpu {
    pub async fn new(window: Arc<Window>) -> Self {
        // Falls back to WebGL2 in browsers without a usable WebGPU.
        let instance = wgpu::util::new_instance_with_webgpu_detection(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        )
        .await;
        let surface = instance.create_surface(window.clone()).expect("create surface");
        let (adapter, device, queue) = request_device(&instance, Some(&surface)).await;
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
        if let Some(format) = formats.iter().find(|f| !f.is_srgb()) {
            config.format = *format;
        }
        surface.configure(&device, &config);

        let overlay = Overlay::new(&device, config.format);
        let renderer = Renderer::new(device, queue, config.format, [config.width, config.height]);
        Self { window, surface, config, max_size, renderer, overlay }
    }

    pub fn size(&self) -> Vec2 {
        self.renderer.size()
    }

    pub fn max_texture_side(&self) -> usize {
        self.max_size as usize
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return; // minimised
        }
        self.config.width = width.min(self.max_size);
        self.config.height = height.min(self.max_size);
        self.surface.configure(self.renderer.device(), &self.config);
        self.renderer.resize([self.config.width, self.config.height]);
    }

    pub fn render(&mut self, frame: &Picture, ui: &mut UiFrame) {
        let output = self.acquire();
        let view = output.as_ref().map(|o| o.texture.create_view(&Default::default()));
        if let Some(view) = &view {
            self.renderer.render(view, frame);
        }
        self.overlay.render(&self.renderer, view.as_ref(), ui);
        if let Some(output) = output {
            self.window.pre_present_notify();
            self.renderer.queue().present(output);
        }
    }

    fn acquire(&self) -> Option<wgpu::SurfaceTexture> {
        use wgpu::CurrentSurfaceTexture::*;
        match self.surface.get_current_texture() {
            Success(texture) | Suboptimal(texture) => return Some(texture),
            Outdated | Lost => self.surface.configure(self.renderer.device(), &self.config),
            Timeout | Occluded => {}
            Validation => log::error!("could not get a surface texture"),
        }
        None
    }
}

pub async fn request_device(
    instance: &wgpu::Instance,
    surface: Option<&wgpu::Surface<'_>>,
) -> (wgpu::Adapter, wgpu::Device, wgpu::Queue) {
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: surface,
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
    (adapter, device, queue)
}
