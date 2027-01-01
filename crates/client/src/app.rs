//! The winit event loop. The GPU is set up asynchronously because browsers require it.

use std::sync::Arc;

use web_time::Instant;
use winit::{
    application::ApplicationHandler,
    event::{ElementState, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy},
    keyboard::PhysicalKey,
    window::{Window, WindowId},
};

use crate::{
    game::Game,
    gpu::Gpu,
    hud::{self, Settings},
    input::Input,
    keybinds::Trigger,
    sounds::{Playing, Speaker},
};

struct App {
    proxy: EventLoopProxy<Gpu>,
    window: Option<Arc<Window>>,
    gpu: Option<Gpu>,
    egui: Option<egui_winit::State>,
    settings: Settings,
    game: Game,
    input: Input,
    /// Set up when something is pressed, as browsers want it.
    speaker: Option<Speaker>,
    no_speaker: bool,
    last_frame: Instant,
}

pub fn run(game: Game, settings: Settings) {
    let event_loop = EventLoop::with_user_event().build().expect("event loop");
    let app = App {
        proxy: event_loop.create_proxy(),
        window: None,
        gpu: None,
        egui: None,
        settings,
        game,
        input: Input::default(),
        speaker: None,
        no_speaker: false,
        last_frame: Instant::now(),
    };

    #[cfg(target_arch = "wasm32")]
    {
        use winit::platform::web::EventLoopExtWebSys;
        event_loop.spawn_app(app);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut app = app;
        event_loop.run_app(&mut app).expect("event loop failed");
    }
}

fn window_attributes() -> winit::window::WindowAttributes {
    let attributes = Window::default_attributes().with_title("Spaceship");
    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::JsCast;
        use winit::platform::web::WindowAttributesExtWebSys;
        let canvas = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id("game"))
            .and_then(|e| e.dyn_into().ok())
            .expect("page has a <canvas id=\"game\">");
        attributes.with_canvas(Some(canvas))
    }
    #[cfg(not(target_arch = "wasm32"))]
    attributes.with_inner_size(winit::dpi::LogicalSize::new(1280, 800))
}

impl ApplicationHandler<Gpu> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let window =
            Arc::new(event_loop.create_window(window_attributes()).expect("create window"));
        self.window = Some(window.clone());

        let proxy = self.proxy.clone();
        let init = async move {
            let gpu = Gpu::new(window).await;
            // Fails only if the event loop has already closed.
            let _ = proxy.send_event(gpu);
        };
        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(init);
        #[cfg(not(target_arch = "wasm32"))]
        pollster::block_on(init);
    }

    fn user_event(&mut self, _: &ActiveEventLoop, mut gpu: Gpu) {
        let window = self.window.as_ref().expect("window exists before gpu");
        // The window may have been resized while the GPU was starting.
        let size = window.inner_size();
        gpu.resize(size.width, size.height);
        self.egui = Some(egui_winit::State::new(
            egui::Context::default(),
            egui::ViewportId::ROOT,
            window,
            None,
            None,
            Some(gpu.max_texture_side()),
        ));
        window.request_redraw();
        self.last_frame = Instant::now();
        self.gpu = Some(gpu);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        // True when the event was meant for the HUD, such as dragging a slider. Releases still
        // reach the game, so nothing gets stuck.
        let for_hud = match (&self.window, &mut self.egui) {
            (Some(window), Some(egui)) => egui.on_window_event(window, &event).consumed,
            _ => false,
        };
        let pressed =
            matches!(event, WindowEvent::KeyboardInput { .. } | WindowEvent::MouseInput { .. });
        if pressed && self.speaker.is_none() && !self.no_speaker {
            self.speaker = Speaker::new();
            self.no_speaker = self.speaker.is_none();
            // On Windows, opening it can swallow the request for the next frame, and then there are no more.
            if let Some(window) = &self.window {
                window.request_redraw();
            }
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(gpu) = &mut self.gpu {
                    gpu.resize(size.width, size.height);
                }
            }
            WindowEvent::Focused(false) => self.input.release_all(),
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(key) = event.physical_key
                    && !event.repeat
                {
                    self.press(Trigger::Key(key), event.state, for_hud);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.input.move_cursor(glam::vec2(position.x as f32, position.y as f32));
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if let Some(trigger) = Trigger::of_button(button) {
                    self.press(trigger, state, for_hud);
                }
            }
            WindowEvent::MouseWheel { delta, .. } if !for_hud => {
                let amount = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 60.0,
                };
                self.input.turn_wheel(amount, &self.settings.keybinds);
            }
            WindowEvent::RedrawRequested => self.redraw(),
            _ => {}
        }
    }
}

impl App {
    fn press(&mut self, trigger: Trigger, state: ElementState, for_hud: bool) {
        match state {
            ElementState::Released => self.input.release(trigger),
            ElementState::Pressed if !for_hud => {
                self.input.press(trigger, &self.settings.keybinds);
            }
            ElementState::Pressed => {}
        }
    }

    fn redraw(&mut self) {
        let (Some(window), Some(gpu), Some(egui)) = (&self.window, &mut self.gpu, &mut self.egui)
        else {
            return;
        };
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32();
        self.last_frame = now;

        let frame = self.game.frame(&mut self.input, gpu.size(), &mut self.settings, dt);
        let noises = self.game.take_noises();
        if let Some(speaker) = &mut self.speaker {
            for noise in &noises {
                let volume = noise.volume * self.settings.volume / 100.0;
                speaker.play(Playing { volume, ..*noise });
            }
        }

        let ctx = egui.egui_ctx().clone();
        let input = egui.take_egui_input(window);
        let (mut ui, platform_output) = hud::run(&ctx, input, &self.game, &mut self.settings);
        egui.handle_platform_output(window, platform_output);

        gpu.render(&frame, &mut ui);
        window.request_redraw();
    }
}
