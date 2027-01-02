//! Placeholder HUD, drawn with egui.

use std::f32::consts::PI;

use egui::{Align2, Area, Color32, FontId, Id, RichText, Sense, StrokeKind, Ui, vec2};
use sim::{
    Biome, BlockKind, Crew, Door, DoorKind, Entity, FlightMode, Item, Layout, Locker, MachineKind,
    StationKind, Target, Usable, World,
};

use crate::{
    bodies,
    decor::Detail,
    displays::{self, PanelId},
    game::{Crosshair, Game},
    gpu::UiFrame,
    held::Model,
    keybinds::{Action, Keybinds},
    look::{Choice, Look, Style},
    open_editor,
    orbit::CLIMB_ANGLE,
    outside,
    picture::Unseen,
    ship_file::ShipLoader,
    vision::Vision,
};

/// Client-side preferences. These are not part of the game state.
pub struct Settings {
    /// Show nothing over the game, for videos.
    pub hidden: bool,
    /// Degrees above the horizon: 90 looks straight down.
    pub camera_angle: f32,
    /// The same while climbing.
    pub climb_angle: f32,
    /// See a wider angle when zoomed out, for more depth, and up to how many degrees. To try it out.
    pub wide_view: bool,
    pub widest_view: f32,
    /// Percent. Light outside the ship that doesn't come from lamps.
    pub background_light: f32,
    /// Percent of the pixels of the screen, each way. The HUD and screens in the game stay sharp.
    pub render_scale: f32,
    /// Which keys do what.
    pub keybinds: Keybinds,
    /// How many decorations there are on ships.
    pub detail: Detail,
    /// For looking at the different biomes.
    pub biome: Biome,
    pub unseen: Unseen,
    pub vision: Vision,
    pub look: Look,
    /// See everything, walk through walls and zoom out further.
    pub debug: bool,
    /// Enemies neither see nor hear the player. Only in debug mode.
    pub unnoticed: bool,
    /// Draw the floor that crew walk on, which is separate from the one they see.
    pub show_nav: bool,
    /// Draw what enemies see, how far they hear the player walk, and where they think that the player is.
    pub show_senses: bool,
    /// Take off this part of the player, or put it back, in the next tick. For debugging.
    pub toggle_part: Option<usize>,
    /// The same, but throws the player this way, as an angle from where they look.
    pub knock: Option<f32>,
    /// The same, but hits the closest wall or machine this hard.
    pub wreck: Option<f32>,
    /// The same, but damages the camera with this number.
    pub blind: Option<u8>,
    /// The same, but adds this ship.
    pub new_ship: Option<Box<Layout>>,
    pub ship_loader: ShipLoader,
    /// Why the editor didn't open, if it didn't.
    pub editor_message: String,
    /// Get a new body in the next tick.
    pub respawn: bool,
    /// The display on a wall that is shown over the game.
    pub panel: Option<PanelId>,
    /// 0..100
    pub volume: f32,
    /// Start over in the next frame. Only when playing alone.
    pub restart: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            hidden: false,
            camera_angle: 50.0,
            climb_angle: CLIMB_ANGLE,
            wide_view: false,
            widest_view: 40.0,
            background_light: 10.0,
            render_scale: 100.0,
            keybinds: Keybinds::default(),
            detail: Detail::default(),
            biome: Biome::default(),
            unseen: Unseen::default(),
            vision: Vision::default(),
            look: Look::default(),
            debug: false,
            unnoticed: false,
            show_nav: false,
            show_senses: false,
            toggle_part: None,
            knock: None,
            wreck: None,
            blind: None,
            new_ship: None,
            ship_loader: ShipLoader::default(),
            editor_message: String::new(),
            respawn: false,
            panel: None,
            volume: 60.0,
            restart: false,
        }
    }
}

/// Runs one egui frame.
pub fn run(
    ctx: &egui::Context,
    input: egui::RawInput,
    game: &Game,
    settings: &mut Settings,
) -> (UiFrame, egui::PlatformOutput) {
    let output = ctx.run_ui(input, |ui| show(ui, game, settings));
    let ui = UiFrame {
        primitives: ctx.tessellate(output.shapes, output.pixels_per_point),
        textures: output.textures_delta,
        pixels_per_point: output.pixels_per_point,
    };
    (ui, output.platform_output)
}

fn show(ui: &mut Ui, game: &Game, settings: &mut Settings) {
    if settings.hidden {
        return;
    }
    let (world, me) = (game.world(), game.me());
    let ctx = ui.ctx().clone();

    // Also when the settings were closed in the meantime.
    let near = world.entities.places[me].on;
    if let Some(ship) = settings.ship_loader.take(world, near) {
        settings.new_ship = Some(ship);
    }
    let window = settings_window(&ctx, game, settings);
    if let Some(window) = window {
        shader_settings(&ctx, window.response.rect, &mut settings.look);
    }

    let using = world.station_used_by(me);
    if let Some(message) = game.message() {
        label(&ctx, "message", Align2::CENTER_TOP, vec2(0.0, 40.0), |ui| {
            egui::Frame::new()
                .fill(Color32::from_black_alpha(200))
                .inner_margin(10)
                .show(ui, |ui| ui.label(RichText::new(message).size(20.0).strong()));
        });
    }
    label(&ctx, "help", Align2::LEFT_TOP, vec2(8.0, 8.0), |ui| {
        // Readable in front of both dark and bright places.
        egui::Frame::new()
            .fill(Color32::from_black_alpha(150))
            .inner_margin(6)
            .corner_radius(4)
            .show(ui, |ui| {
                ui.label(match world.wall_beside(me) {
                    Some(_) => outside::help(&settings.keybinds, world.is_dangling(me)),
                    None => help(&settings.keybinds, world, using),
                });
            });
    });

    if let Some(crosshair) = game.crosshair().filter(|_| !ctx.is_pointer_over_egui()) {
        ctx.set_cursor_icon(egui::CursorIcon::None);
        draw_crosshair(&ctx, &settings.keybinds, crosshair);
    }

    let prompt = being_printed(world, me)
        .or_else(|| prompt(&settings.keybinds, world, me, using))
        .or_else(|| outside::prompt(&settings.keybinds, world, me))
        .or_else(|| repair_prompt(&settings.keybinds, game));
    let prompt = prompt.or_else(|| {
        let pointed = game.pointed().filter(|panel| settings.panel != Some(*panel))?;
        displays::Hanging::new(world, pointed)
            .map(|_| settings.keybinds.prompt(Action::Look, "Look closer"))
    });
    for &(id, at) in game.panels() {
        // The mouse is in pixels too.
        let at = egui::pos2(at.x, at.y) / ctx.pixels_per_point();
        if settings.panel == Some(id) {
            show_panel(&ctx, world, &mut settings.panel, at);
        } else {
            draw_arrow(&ctx, at);
        }
    }
    if let Some(prompt) = prompt {
        label(&ctx, "prompt", Align2::CENTER_BOTTOM, vec2(0.0, -110.0), |ui| {
            ui.label(RichText::new(prompt).size(20.0).strong());
        });
    }

    label(&ctx, "body", Align2::LEFT_BOTTOM, vec2(12.0, -12.0), |ui| body(ui, world, me));
    if let Some(crew) = world.entities.crews.get(me) {
        label(&ctx, "inventory", Align2::CENTER_BOTTOM, vec2(0.0, -12.0), |ui| {
            if let Some((station, _)) = using
                && let Some(open) = world.entities.lockers.get(station)
            {
                locker(ui, &settings.keybinds, open);
            }
            inventory(ui, &settings.keybinds, crew, world.rope_left(me));
        });
    }
}

fn settings_window(
    ctx: &egui::Context,
    game: &Game,
    settings: &mut Settings,
) -> Option<egui::InnerResponse<Option<()>>> {
    let (world, me) = (game.world(), game.me());
    egui::Window::new("Settings").anchor(Align2::RIGHT_TOP, vec2(-8.0, 8.0)).resizable(false).show(
        ctx,
        |ui| {
            ui.label("Camera angle, and while climbing");
            ui.horizontal(|ui| {
                for (angle, lowest) in
                    [(&mut settings.camera_angle, 30.0), (&mut settings.climb_angle, 10.0)]
                {
                    ui.add(egui::Slider::new(angle, lowest..=90.0).integer().suffix("°"));
                }
            });
            ui.label("Background light");
            ui.add(
                egui::Slider::new(&mut settings.background_light, 0.0..=100.0)
                    .integer()
                    .suffix("%"),
            );
            egui::ComboBox::from_label("Decorations")
                .selected_text(settings.detail.name())
                .show_ui(ui, |ui| {
                    for detail in Detail::ALL {
                        ui.selectable_value(&mut settings.detail, detail, detail.name());
                    }
                })
                .response
                .on_hover_text("Fewer are faster. They are only visual");
            ui.label("Render scale").on_hover_text("Lower is faster, but less sharp");
            ui.add(
                egui::Slider::new(&mut settings.render_scale, 25.0..=100.0)
                    .step_by(5.0)
                    .suffix("%"),
            );
            ui.label("Volume");
            ui.add(egui::Slider::new(&mut settings.volume, 0.0..=100.0).integer().suffix("%"));
            // Only whoever runs the server can change the world or cheat.
            ui.add_enabled_ui(game.is_trusted(), |ui| {
                egui::ComboBox::from_label("Biome")
                    .selected_text(settings.biome.rules().title)
                    .show_ui(ui, |ui| {
                        for biome in Biome::ALL {
                            let rules = biome.rules();
                            let option =
                                ui.selectable_value(&mut settings.biome, biome, rules.title);
                            option.on_hover_ui(|ui| {
                                ui.label(rules.description);
                                if !rules.flavour.is_empty() {
                                    ui.label(egui::RichText::new(rules.flavour).italics().weak());
                                }
                            });
                        }
                    });
                ui.checkbox(&mut settings.debug, "Debug: see all, no walls");
                ui.checkbox(&mut settings.show_senses, "Debug: what enemies see and hear")
                    .on_hover_text(
                        "Yellow, orange or red: what they see, which is less while you crouch\n\
                         Blue: where they hear you walk\n\
                         Purple: where they think you are",
                    );
            });
            if settings.debug {
                ui.checkbox(&mut settings.unnoticed, "Invisible to enemies")
                    .on_hover_text("They neither see nor hear you, whatever you do");
                ui.collapsing("Take off body parts", |ui| {
                    let (plan, parts) = (&world.entities.anatomies[me], &world.entities.parts[me]);
                    for (i, part) in plan.parts.iter().enumerate().skip(1) {
                        if ui.selectable_label(parts.has(i), &part.name).clicked() {
                            settings.toggle_part = Some(i);
                        }
                    }
                });
                if ui.button("Damage the closest wall or machine").clicked() {
                    settings.wreck = Some(90.0);
                }
                let loader = &mut settings.ship_loader;
                let button = egui::Button::new("Add a ship from a file...");
                if ui.add_enabled(!loader.is_busy(), button).clicked() {
                    loader.choose(world.tick);
                }
                if !loader.message.is_empty() {
                    ui.label(&loader.message);
                }
                ui.horizontal(|ui| {
                    ui.label("Damage camera");
                    let on = &world.entities.structures[world.entities.places[me].on].layout;
                    for number in (0..).take_while(|number| on.camera(*number).is_some()) {
                        if ui.button((number + 1).to_string()).clicked() {
                            settings.blind = Some(number);
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Blast from");
                    for (name, push) in [("ahead", PI), ("behind", 0.0)] {
                        if ui.button(name).clicked() {
                            settings.knock = Some(push);
                        }
                    }
                });
            }
            egui::ComboBox::from_label("Unseen outside")
                .selected_text(format!("{:?}", settings.unseen))
                .show_ui(ui, |ui| {
                    for unseen in [Unseen::Flat, Unseen::Dimmed] {
                        ui.selectable_value(&mut settings.unseen, unseen, format!("{unseen:?}"));
                    }
                });
            egui::ComboBox::from_label("Vision").selected_text(settings.vision.name()).show_ui(
                ui,
                |ui| {
                    for vision in Vision::ALL {
                        ui.selectable_value(&mut settings.vision, vision, vision.name());
                    }
                },
            );
            ui.horizontal(|ui| {
                ui.checkbox(&mut settings.show_nav, "Debug: navmesh");
                ui.checkbox(&mut settings.wide_view, "Wide view").on_hover_text(
                    "Sees a wider angle when zoomed out, up to this. It is from closer, so it shows about as much",
                );
                let slider = egui::Slider::new(&mut settings.widest_view, 20.0..=70.0);
                ui.add_enabled(settings.wide_view, slider.integer().suffix("°"));
            });
            ui.horizontal(|ui| {
                if ui.button("Respawn").on_hover_text("Start again with a new body").clicked() {
                    settings.respawn = true;
                }
                if ui.button("Floorplan editor").clicked() {
                    settings.editor_message = open_editor::open().err().unwrap_or_default();
                }
            });
            if !settings.editor_message.is_empty() {
                ui.label(&settings.editor_message);
            }
            if game.is_alone() && ui.button("Restart").clicked() {
                settings.restart = true;
            }
            if world.players.len() > 1 {
                ui.label(format!("{} players", world.players.len()));
            }
        },
    )
}

/// Above something that can be opened with a right click. Points down at it.
fn draw_arrow(ctx: &egui::Context, tip: egui::Pos2) {
    let layer = egui::LayerId::new(egui::Order::Background, Id::unique("arrows"));
    // Displays look slanted, so one of their corners is higher than the middle.
    let tip = tip - vec2(0.0, 18.0);
    let points = vec![tip + vec2(-8.0, -8.0), tip, tip + vec2(8.0, -8.0)];
    // Readable in front of both dark and bright places.
    for (width, color) in [(6.0, Color32::from_black_alpha(200)), (3.0, Color32::WHITE)] {
        ctx.layer_painter(layer).line(points.clone(), egui::Stroke::new(width, color));
    }
}

/// A copy of a display on a wall, large enough to read. `at` is the middle of its lower edge.
fn show_panel(ctx: &egui::Context, world: &World, panel: &mut Option<PanelId>, at: egui::Pos2) {
    /// Pixels for each metre of the display.
    const SCALE: f32 = 160.0;
    let Some((size, shapes)) = panel.and_then(|panel| displays::flat(world, panel)) else {
        return;
    };
    let mut open = true;
    let window = egui::Window::new("Display")
        .id(Id::unique("panel"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .min_width(size.x * SCALE)
        .default_width(size.x * SCALE)
        .pivot(Align2::CENTER_BOTTOM)
        .fixed_pos(at - vec2(0.0, 20.0))
        .show(ctx, |ui| {
            let (rect, response) =
                ui.allocate_exact_size(vec2(size.x, size.y) * SCALE, Sense::click());
            // One mesh, so that no gaps show between the pixels of letters.
            let mut mesh = egui::Mesh::default();
            for (corners, color) in shapes {
                let [r, g, b] = (color.clamp(glam::Vec3::ZERO, glam::Vec3::ONE) * 255.0).to_array();
                let first = mesh.vertices.len() as u32;
                for corner in corners {
                    let at = rect.center() + vec2(corner.x, -corner.y) * SCALE;
                    mesh.colored_vertex(at, Color32::from_rgb(r as u8, g as u8, b as u8));
                }
                mesh.add_triangle(first, first + 1, first + 2);
                mesh.add_triangle(first, first + 2, first + 3);
            }
            ui.painter().with_clip_rect(rect).add(mesh);
            response.secondary_clicked()
        });
    if !open || window.is_some_and(|window| window.inner == Some(true)) {
        *panel = None;
    }
}

/// What the wrench does now.
fn repair_prompt(keybinds: &Keybinds, game: &Game) -> Option<String> {
    let world = game.world();
    let target = game.repairing()?;
    let name = match target {
        Target::Segment(on, number) => {
            let mut segments = world.entities.structures[on].layout.segments();
            match segments.nth(number)?.1.kind {
                BlockKind::Window => "window",
                BlockKind::Screen => "screen",
                BlockKind::Cover => "cover",
                _ => "wall",
            }
        }
        Target::Machine(machine) => match world.entities.machines.get(machine)?.kind {
            MachineKind::Engine => "engine",
            MachineKind::Battery => "battery",
            MachineKind::Camera(_) => "camera",
            MachineKind::LifeSupport => "life support",
            MachineKind::Turret(_) => "turret",
            MachineKind::Thruster => "thruster",
        },
    };
    let button = keybinds.name(Action::Shoot);
    Some(format!("[Hold {button}] Repair {name}: {:.0}%", world.state(target) * 100.0))
}

/// For the dead, how far their new body is.
fn being_printed(world: &World, me: Entity) -> Option<String> {
    let player = world.entities.crews.get(me)?.player;
    let progress = world.printed(player?).filter(|_| !world.alive(me))?;
    Some(format!("Printing your new body: {:.0}%", progress * 100.0))
}

/// What is in a locker, by slot.
fn locker(ui: &mut Ui, keybinds: &Keybinds, locker: &Locker) {
    let name =
        |item: Option<(Item, u8)>| item.map_or("empty".to_string(), |(i, _)| item_name(i).into());
    let items = Action::SLOTS.iter().zip(&locker.items).skip(1);
    let items: Vec<String> =
        items.map(|(slot, item)| format!("{}: {}", keybinds.name(*slot), name(*item))).collect();
    ui.label(RichText::new(format!("In the locker:  {}", items.join("   "))).strong());
}

/// What interacting does now, or why nothing works.
fn prompt(
    keybinds: &Keybinds,
    world: &World,
    me: Entity,
    using: Option<(Entity, StationKind)>,
) -> Option<String> {
    let stations = &world.entities.stations;
    let carrying = world.entities.crews.get(me).is_some_and(|crew| crew.carrying.is_some());
    let stuck = world.alive(me) && world.speed(me) == 0.0;
    let hands_full =
        || format!("Hands full: [{}] to put it away and crawl", keybinds.name(Action::Slot1));
    let what = match (using, world.in_reach(me)) {
        _ if !world.in_control(me) => return None,
        _ if world.is_climbing(me) && (stuck || world.way_in(me).is_some()) => return None,
        (None, _) if carrying => match world.patient(me) {
            Some(patient) if patient == me => "Attach to yourself",
            Some(_) => "Attach to them",
            None => "Put down",
        },
        (Some((_, StationKind::Helm)), _) => "Leave helm",
        (Some((_, StationKind::Radar)), _) => "Leave radar",
        (Some((_, StationKind::Turret(_))), _) => "Leave turret",
        (Some((_, StationKind::Healer)), _) => "Step out",
        (Some((_, StationKind::Printer)), _) => "Leave clone printer",
        (Some((_, StationKind::Locker)), _) => "Close locker",
        (None, Some((station, Usable::Station(kind)))) => match kind {
            _ if !world.may_use(me, station) => return Some("Locked".into()),
            _ if stations[station].user.is_some() => return Some("In use".into()),
            StationKind::Helm => "Pilot ship",
            StationKind::Radar => "Control radar",
            StationKind::Turret(_) => "Control turret",
            StationKind::Healer => "Step into the healing tube",
            StationKind::Printer => "Use clone printer",
            StationKind::Locker => "Open locker",
        },
        (None, Some((door, Usable::Door))) => {
            let Door { kind, opening, open, .. } = world.entities.doors[door];
            // Heavy doors stop before they hit someone.
            let waits = world.swings_into_someone(door, (open + 0.02).min(1.0));
            let blocked = world.is_blocked(door);
            match (kind, opening) {
                (DoorKind::Hatch(_), true) if blocked => {
                    return Some("Someone is in the way of the hatch".into());
                }
                (DoorKind::Automatic(_), _) => return None,
                (DoorKind::Hatch(_), true) => "Close hatch",
                (DoorKind::Hatch(_), false) => "Open hatch",
                (DoorKind::Street(_), true) if waits => {
                    return Some("Step back from the door".into());
                }
                (DoorKind::Street(_), true) if blocked => {
                    return Some("Someone is in the way of the door".into());
                }
                (DoorKind::Street(_), true) => "Close door",
                (DoorKind::Street(_), false) => "Open door",
            }
        }
        (None, Some((_, Usable::Piece))) if stuck => {
            let pick_up = keybinds.prompt(Action::Interact, "Pick up");
            return Some(format!("{pick_up}\n{}", hands_full()));
        }
        (None, Some((_, Usable::Piece))) => "Pick up",
        (None, None) if stuck => return Some(hands_full()),
        (None, None) => return None,
    };
    Some(keybinds.prompt(Action::Interact, what))
}

/// What the keys do now, in the corner.
fn help(keybinds: &Keybinds, world: &World, using: Option<(Entity, StationKind)>) -> String {
    use Action::*;
    let key = |action| keybinds.name(action);
    let keys = |actions: &[Action]| keybinds.names(actions);
    let Some((station, kind)) = using else {
        let slots = Action::SLOTS;
        return [
            format!("{}: move", keys(&Action::WALK)),
            format!("{}: jump", key(Jump)),
            format!("{}: crouch, or lunge in a jump", keybinds.all_names(Crouch)),
            format!("{}: use", key(Interact)),
            format!(
                "{}: empty hands, {}: guns, {}: wrench, {}: safety rope",
                key(slots[0]),
                keys(&slots[1..4]),
                key(slots[4]),
                key(TieIn)
            ),
            format!("{}: shoot or repair", key(Shoot)),
            format!("{}: reload", key(Reload)),
            format!("{}: zoom", keys(&[ZoomIn, ZoomOut])),
            outside::camera_help(keybinds),
        ]
        .join("\n");
    };
    match kind {
        StationKind::Turret(_) => {
            format!("Mouse: aim the turret and its radar\nHold {}: shoot", key(Shoot))
        }
        StationKind::Healer => {
            "Stand still to heal\nLost parts have to be put back on first".into()
        }
        StationKind::Printer => {
            let colours = keys(&Action::SLOTS);
            format!("{colours}: change your colour\nPrints a new body for whoever dies")
        }
        StationKind::Locker => {
            format!("{}: swap what is in that slot", keys(&Action::SLOTS[1..]))
        }
        StationKind::Helm => {
            let ship = world.entities.places[station].on;
            let thrust = match world.entities.ships[ship].mode {
                FlightMode::Fine => "thrust",
                FlightMode::Cruise => "throttle",
            };
            [
                format!("{}: {thrust}", keys(&[Ahead, Astern])),
                format!("{}: strafe", keys(&[StrafeLeft, StrafeRight])),
                format!("{}: turn", keys(&[TurnLeft, TurnRight])),
                format!("{}: fine mode", key(Slot1)),
                format!("{}: cruise mode", key(Slot2)),
                format!("{}: leave", key(Interact)),
            ]
            .join("\n")
        }
        StationKind::Radar => [
            format!("{}: automatic", key(Slot1)),
            format!("{}: manual, scans where you look", key(Slot2)),
            format!("{}: off", key(Slot3)),
        ]
        .join("\n"),
    }
}

/// A menu of its own, below the other one.
fn shader_settings(ctx: &egui::Context, below: egui::Rect, look: &mut Look) {
    let at = below.left_bottom() + vec2(0.0, 8.0);
    let height = ctx.content_rect().bottom() - at.y - 10.0;
    egui::Window::new("Shader settings")
        .default_open(false)
        .fixed_pos(at)
        .resizable(false)
        .vscroll(true)
        .default_height(height.min(445.0))
        .max_height(height)
        .show(ctx, |ui| {
            let now = Style::ALL.iter().find(|style| Look::new(**style) == *look);
            let name = now.map_or("Custom".into(), |style| format!("{style:?}"));
            egui::ComboBox::from_label("Style").selected_text(name).show_ui(ui, |ui| {
                for style in Style::ALL {
                    if ui.selectable_label(Some(style) == now, format!("{style:?}")).clicked() {
                        *look = Look::new(*style);
                    }
                }
            });
            ui.separator();
            let mut dithered = look.is_dithered();
            if ui.checkbox(&mut dithered, "Dither").changed() {
                look.turn_dither(dithered);
            }
            ui.add_enabled_ui(dithered, |ui| {
                ui.indent("dither", |ui| {
                    choose(ui, "Where", &mut look.dither);
                    choose(ui, "Pattern", &mut look.pattern);
                });
            });
            choose(ui, "Palette", &mut look.palette);
            egui::Grid::new("effects").num_columns(2).show(ui, |ui| {
                for i in 0..look.numbers().len() {
                    effect(ui, look, i);
                    ui.end_row();
                }
            });
        });
}

/// A switch and a slider for one of `Look::numbers`.
fn effect(ui: &mut Ui, look: &mut Look, i: usize) {
    let on = look.is_on(i);
    let (name, ..) = look.numbers()[i];
    let (title, help) = match name {
        "pixels" => ("Pixels", "How large they are"),
        "shades" => ("Shades", "How many dithering leaves"),
        "tint" => ("Tint", "How much of the palette to use"),
        "contrast" => ("Contrast", "Darker shadows and brighter lights, but never on ships"),
        "outline" => ("Outline", "Lines around things"),
        "glow" => ("Glow", "Light spills over from bright things"),
        "grain" => ("Grain", "Noise, like on film"),
        "scanlines" => ("Scanlines", "Like an old screen"),
        "fringe" => ("Fringe", "Colours come apart towards the edges, but never on ships"),
        "vignette" => ("Vignette", "Dark corners"),
        "aboard" => ("Calm aboard", "How strong the effects are on ships, compared to outside"),
        other => (other, ""),
    };
    if let Some(mut on) = on {
        if ui.checkbox(&mut on, title).on_hover_text(help).changed() {
            look.turn(i, on);
        }
    } else {
        ui.label(title).on_hover_text(help);
    }
    let (_, value, range) = &mut look.numbers()[i];
    let slider = egui::Slider::new(*value, range.clone());
    let slider = if name == "shades" { slider.integer() } else { slider.max_decimals(2) };
    // Moving it is a clear enough sign that it should do something.
    if ui.add(slider).changed() {
        look.off[i] = false;
    }
}

fn choose<T: Choice>(ui: &mut Ui, name: &str, value: &mut T) {
    egui::ComboBox::from_label(name).selected_text(format!("{value:?}")).show_ui(ui, |ui| {
        for one in T::ALL {
            ui.selectable_value(value, *one, format!("{one:?}"));
        }
    });
}

/// The circle that shots go to. It has a dark edge, to be readable on everything.
fn draw_crosshair(ctx: &egui::Context, keybinds: &Keybinds, crosshair: Crosshair) {
    let scale = ctx.pixels_per_point();
    let at = egui::pos2(crosshair.at.x, crosshair.at.y) / scale;
    let radius = (crosshair.radius / scale).max(3.0);
    let layer = egui::LayerId::new(egui::Order::Background, Id::unique("crosshair"));
    let painter = ctx.layer_painter(layer);
    let color = match crosshair {
        Crosshair { reloading: Some(_), .. } => Color32::from_gray(130),
        Crosshair { empty: true, .. } => Color32::from_rgb(230, 70, 60),
        Crosshair { on_target: true, .. } => Color32::from_rgb(255, 170, 60),
        _ => Color32::from_gray(240),
    };
    painter.circle_stroke(at, radius, (3.5, Color32::from_black_alpha(130)));
    painter.circle_stroke(at, radius, (1.5, color));
    // Guns can wobble away from it.
    let cursor = egui::pos2(crosshair.cursor.x, crosshair.cursor.y) / scale;
    painter.circle_filled(cursor, 2.2, Color32::from_black_alpha(130));
    painter.circle_filled(cursor, 1.2, color);
    if let Some(done) = crosshair.reloading {
        let points = (0..=40).map(|i| {
            let angle = i as f32 / 40.0 * done * 2.0 * PI - PI / 2.0;
            at + vec2(angle.cos(), angle.sin()) * (radius + 6.0)
        });
        painter.add(egui::Shape::line(points.collect(), (3.0, Color32::WHITE)));
    } else if crosshair.empty {
        let below = at + vec2(0.0, radius + 6.0);
        let font = FontId::proportional(14.0);
        let text = keybinds.prompt(Action::Reload, "Reload");
        painter.text(below, Align2::CENTER_TOP, text, font, color);
    }
}

/// Anchored content that lets clicks through to the game.
fn label(
    ctx: &egui::Context,
    id: &'static str,
    align: Align2,
    offset: egui::Vec2,
    contents: impl FnOnce(&mut Ui),
) {
    Area::new(Id::unique(id)).anchor(align, offset).interactable(false).show(ctx, |ui| {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        contents(ui);
    });
}

/// How healthy each part is.
fn body(ui: &mut Ui, world: &World, me: Entity) {
    let outline = bodies::outline(&world.entities.anatomies[me]);
    let points = || outline.iter().flatten().flat_map(|(a, b, _)| [*a, *b]);
    let min = points().fold(glam::Vec2::MAX, glam::Vec2::min) - 0.15;
    let max = points().fold(glam::Vec2::MIN, glam::Vec2::max) + 0.15;
    let scale = 130.0 / (max - min).max_element();
    let size = (max - min) * scale;
    let (rect, _) = ui.allocate_exact_size(vec2(size.x, size.y), Sense::hover());
    ui.painter().rect_filled(rect, 4.0, Color32::from_black_alpha(200));
    let at =
        |p: glam::Vec2| rect.left_bottom() + vec2((p.x - min.x) * scale, (min.y - p.y) * scale);
    let plan = &world.entities.anatomies[me];
    for (i, lines) in outline.iter().enumerate() {
        let health = world.entities.parts[me].0[i].map(|now| now / plan.parts[i].health);
        let color = match health {
            Some(health) => {
                Color32::from_rgb(200, 60, 50).lerp_to_gamma(Color32::from_gray(190), health)
            }
            None => Color32::from_gray(45),
        };
        for (a, b, width) in lines {
            ui.painter().line_segment([at(*a), at(*b)], (width * scale, color));
        }
    }
}

/// `rope` is how much is left of it, for those who are tied in.
fn inventory(ui: &mut Ui, keybinds: &Keybinds, crew: &Crew, rope: Option<f32>) {
    ui.vertical_centered(|ui| {
        let name = crew.held().map_or("Hands", item_name);
        ui.label(match crew.held().and_then(Item::gun) {
            Some(gun) => {
                let left = crew.shooting.loaded[crew.selected];
                let color = if left == 0 { Color32::LIGHT_RED } else { Color32::WHITE };
                let text = format!("{name}  {left} / {}", gun.magazine);
                RichText::new(text).size(18.0).strong().color(color)
            }
            None => RichText::new(name),
        });
        ui.horizontal(|ui| {
            for (i, item) in crew.inventory.iter().enumerate() {
                let selected = crew.selected == i;
                let accent = if selected { Color32::GOLD } else { Color32::DARK_GRAY };
                let (rect, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
                let painter = ui.painter();
                painter.rect_filled(rect, 4.0, Color32::from_black_alpha(200));
                painter.rect_stroke(rect, 4.0, (2.0, accent), StrokeKind::Inside);
                if let Some(item) = item {
                    let Model { size, color, .. } = Model::new(*item);
                    let icon =
                        egui::Rect::from_center_size(rect.center(), vec2(size.x, size.y) * 60.0);
                    // The gun is nearly black, so lift every icon a little.
                    let [r, g, b] =
                        ((color + 0.12).min(glam::Vec3::ONE) * 255.0).to_array().map(|c| c as u8);
                    painter.rect_filled(icon, 0.0, Color32::from_rgb(r, g, b));
                }
                if item.and_then(Item::gun).is_some() {
                    painter.text(
                        rect.max - vec2(6.0, 3.0),
                        Align2::RIGHT_BOTTOM,
                        crew.shooting.loaded[i],
                        FontId::proportional(13.0),
                        Color32::LIGHT_GRAY,
                    );
                }
                painter.text(
                    rect.min + vec2(6.0, 4.0),
                    Align2::LEFT_TOP,
                    Action::SLOTS.get(i).map_or(String::new(), |slot| keybinds.name(*slot)),
                    FontId::proportional(13.0),
                    if selected { Color32::GOLD } else { Color32::GRAY },
                );
            }
            outside::gear(ui, keybinds, rope);
        });
    });
}

fn item_name(item: Item) -> &'static str {
    match item {
        Item::Pistol => "Pistol",
        Item::Rifle => "Rifle",
        Item::Shotgun => "Shotgun",
        Item::Wrench => "Wrench",
        Item::Turret => "Turret",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Input;

    /// Shows one frame, and returns where all texts are.
    fn frame(
        ctx: &egui::Context,
        game: &Game,
        settings: &mut Settings,
        events: Vec<egui::Event>,
    ) -> Vec<(String, egui::Rect)> {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 800.0));
        let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
        let mut output = ctx.run_ui(input, |ui| show(ui, game, settings));
        output.textures_delta.clear();
        let text = |shape: egui::epaint::ClippedShape| match shape.shape {
            egui::Shape::Text(text) => {
                Some((text.galley.text().to_owned(), text.visual_bounding_rect()))
            }
            _ => None,
        };
        output.shapes.into_iter().filter_map(text).collect()
    }

    #[test]
    fn copies_of_displays_open_right_above_them() {
        let screen = glam::vec2(1280.0, 800.0);
        let look = |pos| {
            let mut world = World::demo(7);
            world.spawn.pos = pos;
            let mut game = Game::alone(world);
            let (mut input, mut settings) = (Input::scripted(0.0), Settings::default());
            game.frame(&mut input, screen, &mut settings, 0.02);
            (game, settings)
        };
        let (game, mut settings) = look(glam::vec2(4.6, -5.8));
        let &[(id, at)] = game.panels() else { panic!("it is in sight") };
        settings.panel = Some(id);
        let ctx = egui::Context::default();
        let mut texts = Vec::new();
        for _ in 0..30 {
            texts = frame(&ctx, &game, &mut settings, Vec::new());
        }
        let (_, title) = texts.iter().find(|(text, _)| text == "Display").unwrap();
        assert!((title.center().x - at.x).abs() < 20.0, "{title:?} is not above {at}");
        assert!((100.0..220.0).contains(&(at.y - title.bottom())), "{title:?} is not above {at}");

        assert!(look(glam::vec2(-4.8, 0.6)).0.panels().is_empty(), "it is in another room");
    }

    #[test]
    fn effects_can_be_switched_in_their_own_menu() {
        let (ctx, game, mut settings) =
            (egui::Context::default(), Game::new(), Settings::default());
        settings.look = Look::new(Style::Nostromo);
        let run = |settings: &mut Settings, events| {
            let mut texts = frame(&ctx, &game, settings, events);
            // Menus take a few frames to open.
            for _ in 0..30 {
                texts = frame(&ctx, &game, settings, Vec::new());
            }
            texts
        };
        let find = |texts: &[(String, egui::Rect)], name: &str| {
            texts.iter().find(|(text, _)| text == name).map(|(_, rect)| rect.center())
        };
        let click = |settings: &mut Settings, at: egui::Pos2| {
            run(settings, vec![egui::Event::PointerMoved(at)]);
            for pressed in [true, false] {
                let button = egui::PointerButton::Primary;
                let modifiers = Default::default();
                run(
                    settings,
                    vec![egui::Event::PointerButton { pos: at, button, pressed, modifiers }],
                );
            }
        };
        let texts = run(&mut settings, Vec::new());
        assert_eq!(find(&texts, "Grain"), None, "it should start collapsed");
        let title = find(&texts, "Shader settings").expect("there is a menu");
        for pressed in [true, false, true, false] {
            let button = egui::PointerButton::Primary;
            let modifiers = Default::default();
            let event = egui::Event::PointerButton { pos: title, button, pressed, modifiers };
            frame(&ctx, &game, &mut settings, vec![egui::Event::PointerMoved(title), event]);
        }
        let texts = run(&mut settings, Vec::new());
        let grain = find(&texts, "Grain").expect("double clicking the title opens it");
        click(&mut settings, grain);
        assert_eq!(settings.look.shown().grain, 0.0);
        click(&mut settings, grain);
        assert_eq!(settings.look, Look::new(Style::Nostromo));
    }

    #[test]
    fn a_missing_editor_is_explained_below_its_button() {
        let (game, mut settings) = (Game::new(), Settings::default());
        let ctx = egui::Context::default();
        // Windows take a frame to find their size.
        frame(&ctx, &game, &mut settings, Vec::new());
        let texts = frame(&ctx, &game, &mut settings, Vec::new());
        let button = texts.iter().find(|(text, _)| text == "Floorplan editor").expect("a button");
        let pos = button.1.center();
        frame(&ctx, &game, &mut settings, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            let (button, modifiers) = (egui::PointerButton::Primary, Default::default());
            let event = egui::Event::PointerButton { pos, button, pressed, modifiers };
            frame(&ctx, &game, &mut settings, vec![event]);
        }
        // Tests are in another folder than the editor.
        assert!(settings.editor_message.contains("cargo build -p editor"));
        let texts = frame(&ctx, &game, &mut settings, Vec::new());
        assert!(texts.iter().any(|(text, _)| *text == settings.editor_message));
    }
}
