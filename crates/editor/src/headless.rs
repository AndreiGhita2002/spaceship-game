//! Runs the editor without a window, to look at it and to test it.

use std::{fs::File, io::BufWriter, path::Path};

use eframe::{
    egui::{self, Context, Event, RawInput, pos2, vec2},
    egui_wgpu, wgpu,
};

use crate::{app::Editor, ship_view::Gpu};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

pub struct Stage {
    pub editor: Editor,
    ctx: Context,
    size: [u32; 2],
    time: f64,
    gpu: Option<Gpu>,
    /// What still has to be given to the GPU.
    textures: egui::TexturesDelta,
}

impl Drop for Stage {
    fn drop(&mut self) {
        // egui complains about textures that nobody used.
        self.textures.clear();
    }
}

impl Stage {
    pub fn new(editor: Editor, size: [u32; 2]) -> Self {
        let mut stage = Self {
            editor,
            ctx: Context::default(),
            size,
            time: 0.0,
            gpu: None,
            textures: Default::default(),
        };
        // egui needs a few frames to lay everything out.
        for _ in 0..3 {
            stage.frame(Vec::new());
        }
        stage
    }

    pub fn frame(&mut self, events: Vec<Event>) -> egui::FullOutput {
        self.frame_with(events, false)
    }

    /// `closing` is a click on the button that closes the window.
    pub fn frame_with(&mut self, events: Vec<Event>, closing: bool) -> egui::FullOutput {
        self.time += 0.05;
        let size = vec2(self.size[0] as f32, self.size[1] as f32);
        let modifiers = events.iter().rev().find_map(|e| match e {
            Event::Key { modifiers, .. } | Event::PointerButton { modifiers, .. } => {
                Some(*modifiers)
            }
            _ => None,
        });
        let mut input = RawInput {
            screen_rect: Some(egui::Rect::from_min_size(pos2(0.0, 0.0), size)),
            time: Some(self.time),
            focused: true,
            events,
            ..Default::default()
        };
        if closing {
            let window = input.viewports.entry(egui::ViewportId::ROOT).or_default();
            window.events.push(egui::ViewportEvent::Close);
        }
        if let Some(modifiers) = modifiers {
            input.events.insert(0, Event::ModifiersChanged(modifiers));
        }
        let mut output = self.ctx.run_ui(input, |ui| self.editor.ui(ui));
        self.textures.append(std::mem::take(&mut output.textures_delta));
        output
    }

    /// As if it was chosen in the menu bar.
    #[cfg(test)]
    pub fn command(&mut self, command: crate::app::Command) {
        let size = vec2(self.size[0] as f32, self.size[1] as f32);
        self.time += 0.05;
        let input = RawInput {
            screen_rect: Some(egui::Rect::from_min_size(pos2(0.0, 0.0), size)),
            time: Some(self.time),
            focused: true,
            ..Default::default()
        };
        let mut command = Some(command);
        let mut output = self.ctx.run_ui(input, |ui| {
            if let Some(command) = command.take() {
                self.editor.command(ui.ctx(), command);
            }
            self.editor.ui(ui);
        });
        self.textures.append(std::mem::take(&mut output.textures_delta));
        self.frame(Vec::new());
    }

    /// It has to be there before the frame that shows something with it.
    pub fn connect(&mut self) -> Result<(), String> {
        if self.gpu.is_none() {
            let gpu = pollster::block_on(find_gpu())?;
            self.editor.ship_view.connect(gpu.clone());
            self.gpu = Some(gpu);
        }
        Ok(())
    }

    /// Saves a picture of the window.
    pub fn picture(&mut self, path: &Path) -> Result<(), String> {
        self.connect()?;
        let output = self.frame(Vec::new());
        let primitives = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        let pixels = pollster::block_on(self.render(&primitives, output.pixels_per_point))?;
        let failed = |e: &dyn std::fmt::Display| format!("Could not save {}: {e}", path.display());
        let file = File::create(path).map_err(|e| failed(&e))?;
        let mut encoder = png::Encoder::new(BufWriter::new(file), self.size[0], self.size[1]);
        encoder.set_color(png::ColorType::Rgba);
        encoder
            .write_header()
            .and_then(|mut writer| writer.write_image_data(&pixels))
            .map_err(|e| failed(&e))
    }

    async fn render(
        &mut self,
        primitives: &[egui::ClippedPrimitive],
        pixels_per_point: f32,
    ) -> Result<Vec<u8>, String> {
        let Gpu { device, queue, egui } = self.gpu.clone().ok_or("there is no GPU")?;
        let mut renderer = egui.write();
        let [width, height] = self.size;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("picture"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        for (id, images) in self.textures.set.drain() {
            images.iter().for_each(|image| renderer.update_texture(&device, &queue, id, image));
        }
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: self.size, pixels_per_point };
        let mut encoder = device.create_command_encoder(&Default::default());
        renderer.update_buffers(&device, &queue, &mut encoder, primitives, &screen);
        let view = texture.create_view(&Default::default());
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        renderer.render(&mut pass.forget_lifetime(), primitives, &screen);

        // Rows in the buffer have to be padded to a multiple of this.
        let stride = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("picture"),
            size: u64::from(stride * height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let layout = wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(stride),
            rows_per_image: None,
        };
        let copy = wgpu::TexelCopyBufferInfo { buffer: &buffer, layout };
        encoder.copy_texture_to_buffer(texture.as_image_copy(), copy, texture.size());
        queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |result| result.expect("map the picture"));
        device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| e.to_string())?;
        let mapped = buffer.slice(..).get_mapped_range().map_err(|e| e.to_string())?;
        let rows = mapped.chunks(stride as usize);
        // Blending leaves meaningless alpha behind.
        let opaque = |p: &[u8]| [p[0], p[1], p[2], 255];
        Ok(rows.flat_map(|row| row[..width as usize * 4].chunks(4).flat_map(opaque)).collect())
    }
}

async fn find_gpu() -> Result<Gpu, String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = instance.request_adapter(&Default::default()).await;
    let adapter = adapter.map_err(|e| e.to_string())?;
    let device = adapter.request_device(&Default::default()).await;
    let (device, queue) = device.map_err(|e| e.to_string())?;
    let egui = egui_wgpu::Renderer::new(&device, FORMAT, Default::default());
    Ok(Gpu { device, queue, egui: std::sync::Arc::new(egui::mutex::RwLock::new(egui)) })
}
