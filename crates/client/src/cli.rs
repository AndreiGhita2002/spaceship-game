//! Command line options, mostly for testing without having to play. Native only.

use std::{
    fs::File,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    str::FromStr,
    thread,
    time::{Duration, Instant},
};

use engine::net::{Client, Listener, Server, Socket, memory_pair};
use glam::{Vec2, vec2};
use sim::{
    Biome, BodyPlan, DT, Faction, FlightMode, Floorplan, Frame, Goal, Item, Layout, NavPoint,
    Place, TICK_RATE, World, creatures,
};
use winit::keyboard::KeyCode;

use crate::{
    app,
    decor::Detail,
    game::{Game, SEED},
    gpu::{Overlay, request_device},
    hud::{self, Settings},
    input::Input,
    keybinds::Trigger,
    look::{Choice, Look, Style},
    picture::{Picture, Unseen},
    renderer::Renderer,
    sounds::{self, Mixer, Sound},
    vision::Vision,
};

const HELP: &str = "\
Usage: spaceship [options]

Starting point:
  --deck N            start on this deck (0 is the top one, or `roof`)
  --pos X,Y           start here, in ship-local metres (+Y is the bow, +X is starboard)
  --outside           start on the platform outside; --pos is then relative to it
  --enemy WHERE:X,Y   add a guard with a rifle, who stands there and looks at the player. WHERE is
                      a deck, `roof` or `outside`, as above. Can be repeated
  --npc-ship X,Y[:X,Y]  add a freighter with a crew of pirates here in the megastructure, who fly it to the
                      second place. Can be repeated
  --floorplan NAME    fly a ship built from this floorplan: freighter, or a file from the editor
  --ship-seed N       what the rooms of that ship are, 1 by default
  --network NUMBER    like --outside, but in another network of streets, counted from 0
  --ship X,Y          put the ship here in the megastructure; the towers' column is at 22,60
  --heading DEGREES   turn the ship, counter-clockwise
  --cruise PERCENT    fly ahead with this throttle from the start, for example into something
  --camera DEGREES    camera angle, 30 to 90
  --wide DEGREES      see a wider angle when zoomed out, up to this, 20 to 70
  --look X,Y          point the camera here instead of at the player
  --biome NAME        towers, concrete, space, debug, outside or maintenance_access
  --seed NUMBER       another sector: 2002 unless told otherwise. The same number gives the same map
                      as in `mapgen`
  --unseen STYLE      flat or dimmed: how to draw the outside where the player can't see
  --light PERCENT     background light outside the ship, 0 to 100
  --detail LEVEL      decorations on ships and in streets: off, low, medium or high
  --scale PERCENT     render the scene with fewer pixels, 25 to 100
  --vision WHERE      around: see in every direction; cone: only in a cone; outside: only in a
                      cone when not on a ship
  --style NAME        standard, clean, pixels, salvage, ink, nostromo or spice: effects over
                      the picture
  --effect NAME=VALUE change one of them afterwards, named as in the settings, like grain=0.5 or
                      dither=unseen. Can be repeated
  --nav               draw the navmesh that crew walk on
  --senses            draw what enemies see and hear, and where they think the player is
  --body NAME         play as another creature: human or spider
  --tune PATH=VALUE   change a number of that body, like stances/0/stride=0.4. Can be repeated
  --debug             see everything, walk through walls and zoom out further
  --invisible         enemies neither see nor hear you. Only together with --debug

Playing together:
  --host ADDRESS      also let others join, for example at 127.0.0.1:7777. Only people who can
                      reach the address can join, so 0.0.0.0 opens it to the whole network
  --connect ADDRESS   join a server instead. The options for the starting point do nothing
                      In the browser, add ?server=ws://127.0.0.1:7777 to the address of the page

Without opening a window (any of these):
  --run SCRIPT        play scripted input as fast as possible, or in real time with others
  --screenshot FILE   save a PNG of the final frame
  --video FILE        record the whole script at 60 frames per second, with sound. Needs ffmpeg
  --sounds FOLDER     save all sounds here as WAV files, and do nothing else
  --no-hud            leave out everything drawn over the game
  --state             print the final world as JSON, without the layouts
  --size WxH          screenshot size, 1280x800 by default

A script is a list of steps separated by spaces, each NAME or NAME:VALUE.
  W, A, S, D, Q, E, F, R, C, 1-6, SPACE, CTRL
                          press a key on the keyboard, whatever it is bound to: by default F
                          interacts, and Q and E turn ships. W+D:0.5 holds both for half a second
  click                   fire. click:1 holds for a second
  rclick                  right click, which opens the display on a wall below the mouse
  aim:90                  look this way from now on: 0 is starboard, 90 is the bow
  slope:-0.5              aim this steeply, in metres up for each metre across
  mouse:0.5,0.3           point the mouse here on the screen instead: 0,0 is the top left corner
  mouse:head              keep it on this part of whoever is closest
  mouse:display           keep it on the closest display on a wall
  part:left-leg           take off this part of the body, or put it back
  respawn                 get a new body
  wreck:100               hit the closest wall or machine this hard
  camera:1                damage this camera of the ship; the third time destroys it
  ship:FILE               add a ship built from this floorplan, or from the freighter
  knock:180               throw the player this way, compared to where they look
  zoom:-3                 turn the mouse wheel; negative zooms out
  turn:90                 turn the camera, as dragging to the right with the middle button does
  turnback                turn it back, as a middle click does
  wait:1                  do nothing for a second

Example: spaceship --deck 1 --run 'aim:90 2 click wait:0.05' --screenshot out.png";

#[derive(Debug, PartialEq)]
enum Step {
    Keys(Vec<KeyCode>, f32),
    Click(f32),
    RightClick,
    Aim(f32),
    Slope(f32),
    Mouse(Vec2),
    Follow(String),
    Part(String),
    Knock(f32),
    Respawn,
    Wreck(f32),
    Blind(f32),
    Ship(String),
    Zoom(f32),
    Turn(f32),
    TurnBack,
    Wait(f32),
}

struct Options {
    deck: Option<usize>,
    pos: Option<Vec2>,
    /// The deck, or `None` for the platform.
    enemies: Vec<(Option<usize>, Vec2)>,
    /// Where they are, and where they fly.
    npc_ships: Vec<(Vec2, Option<Vec2>)>,
    floorplan: Option<String>,
    ship_seed: u64,
    /// Which of the surfaces to start on.
    outside: Option<usize>,
    ship: Option<Vec2>,
    heading: f32,
    cruise: Option<f32>,
    host: Option<String>,
    connect: Option<String>,
    camera: Option<f32>,
    wide: Option<f32>,
    look: Option<Vec2>,
    light: Option<f32>,
    scale: Option<f32>,
    detail: Detail,
    biome: Biome,
    seed: u64,
    unseen: Unseen,
    vision: Vision,
    style: Look,
    nav: bool,
    senses: bool,
    body: Option<BodyPlan>,
    tune: Vec<(String, f32)>,
    debug: bool,
    unnoticed: bool,
    script: Option<Vec<Step>>,
    screenshot: Option<PathBuf>,
    video: Option<PathBuf>,
    sounds: Option<PathBuf>,
    no_hud: bool,
    state: bool,
    size: [u32; 2],
}

pub fn run() {
    let options = match parse(std::env::args().skip(1)) {
        Ok(Some(options)) => options,
        Ok(None) => return println!("{HELP}"),
        Err(error) => fail(&error),
    };
    if let Some(folder) = &options.sounds {
        return save_sounds(folder).unwrap_or_else(|error| fail(&error));
    }
    let mut game = match start(&options) {
        Ok(game) => game,
        Err(error) => fail(&error),
    };
    game.focus = options.look;
    let mut settings = Settings {
        debug: options.debug,
        unnoticed: options.unnoticed,
        hidden: options.no_hud,
        biome: options.biome,
        unseen: options.unseen,
        vision: options.vision,
        look: options.style,
        detail: options.detail,
        show_nav: options.nav,
        show_senses: options.senses,
        ..Default::default()
    };
    if let Some(angle) = options.camera {
        settings.camera_angle = angle;
    }
    if let Some(angle) = options.wide {
        settings.wide_view = true;
        settings.widest_view = angle;
    }
    if let Some(light) = options.light {
        settings.background_light = light;
    }
    if let Some(scale) = options.scale {
        settings.render_scale = scale;
    }
    if options.script.is_none()
        && options.screenshot.is_none()
        && options.video.is_none()
        && !options.state
    {
        return app::run(game, settings);
    }
    if let Err(error) = run_headless(game, settings, &options) {
        fail(&error);
    }
}

/// Sets up the world, or joins one.
fn start(options: &Options) -> Result<Game, String> {
    let world = world(options)?;
    let client = if let Some(address) = &options.connect {
        Client::new(Socket::connect(address)?)
    } else if let Some(address) = &options.host {
        let listener =
            Listener::new(address).map_err(|e| format!("could not listen at {address}: {e}"))?;
        log::info!("others can join at {}", listener.address());
        let mut server = Server::new(world);
        let (ours, theirs) = memory_pair();
        server.add_local(theirs);
        // Not in the game loop, which stops when the window is hidden.
        thread::spawn(move || server.run(listener));
        Client::new(ours)
    } else {
        return Ok(Game::alone(world));
    };
    let mut game = Game::new();
    game.join(client);
    game.wait_until_joined()?;
    Ok(game)
}

fn world(options: &Options) -> Result<World, String> {
    let mut world = match &options.floorplan {
        Some(name) => World::with_ship(options.seed, floorplan(name)?.build(options.ship_seed)?),
        None => World::demo(options.seed),
    };
    if let Some(plan) = &options.body {
        world.crew = plan.clone().into();
    }
    if !options.tune.is_empty() {
        world.crew = tuned(&world.crew, &options.tune)?.into();
    }
    if options.biome != world.biome {
        world.change_biome(options.biome);
    }
    let ship = world.spawn.on;
    let pos = options.ship.unwrap_or_default().extend(0.0);
    world.entities.frames[ship] = Frame { heading: options.heading, ..Frame::at(pos) };
    if let Some(throttle) = options.cruise {
        let ship = &mut world.entities.ships[ship];
        (ship.mode, ship.throttle) = (FlightMode::Cruise, throttle.clamp(0.0, 1.0));
    }
    let mut spawn = world.spawn;
    if let Some(number) = options.outside {
        let count = world.surfaces().count();
        let found = world.surfaces().nth(number);
        let platform = found.ok_or(format!("there are only {count} places outside"))?;
        spawn = Place { on: platform, deck: 0, pos: Vec2::ZERO };
    } else {
        spawn.deck = options.deck.unwrap_or(spawn.deck);
    }
    spawn.pos = options.pos.unwrap_or(spawn.pos);
    let layout = &world.entities.structures[spawn.on].layout;
    if spawn.deck >= layout.decks.len() && spawn.deck != Layout::ROOF {
        return Err(format!("there are only {} decks, counted from 0", layout.decks.len()));
    }
    if !layout.covers(spawn.pos) {
        return Err(format!("{} is outside the hull", spawn.pos));
    }
    world.spawn = spawn;
    for (deck, pos) in &options.enemies {
        let on = if deck.is_some() { Some(ship) } else { world.surfaces().next() };
        let on = on.ok_or("there is nothing outside")?;
        let spot = NavPoint { deck: deck.unwrap_or(0), pos: *pos };
        let guard = world.add_guard(creatures::human(), on, [spot, spot], Item::Rifle);
        let frames = &world.entities.frames;
        let player = frames[on].to_local(frames[spawn.on].to_world(spawn.pos.extend(0.0)));
        world.entities.bodies[guard].facing = (player.truncate() - *pos).to_angle();
    }
    for (at, to) in &options.npc_ships {
        const CREW: usize = 6;
        let layout = Floorplan::demo().build(options.ship_seed)?;
        let orders = to.map(|to| Goal::GoTo { to, within: 10.0 });
        let frame = Frame::at(at.extend(0.0));
        world.add_crewed_ship(layout, frame, Faction::Pirates, CREW, Vec::from_iter(orders));
    }
    Ok(world)
}

fn deck_number(text: &str) -> Result<usize, String> {
    if text == "roof" { Ok(Layout::ROOF) } else { number(text) }
}

fn floorplan(name: &str) -> Result<Floorplan, String> {
    if name == "freighter" {
        return Ok(Floorplan::demo());
    }
    let text = std::fs::read_to_string(name).map_err(|e| format!("could not read {name}: {e}"))?;
    Floorplan::from_file(&text).map_err(|e| format!("{name}: {e}"))
}

/// To try numbers without building again.
fn tuned(plan: &BodyPlan, changes: &[(String, f32)]) -> Result<BodyPlan, String> {
    let mut data = serde_json::to_value(plan).expect("bodies are serialisable");
    for (path, value) in changes {
        let old = data.pointer_mut(path).filter(|old| old.is_number());
        *old.ok_or(format!("the body has no number at {path}"))? = (*value).into();
    }
    let plan: BodyPlan = serde_json::from_value(data).map_err(|e| e.to_string())?;
    plan.problem().map_or(Ok(plan), Err)
}

fn fail(error: &str) -> ! {
    eprintln!("error: {error}\nTry --help.");
    std::process::exit(2);
}

/// Returns `None` if help was asked for.
fn parse(mut args: impl Iterator<Item = String>) -> Result<Option<Options>, String> {
    let mut options = Options {
        deck: None,
        pos: None,
        enemies: Vec::new(),
        npc_ships: Vec::new(),
        floorplan: None,
        ship_seed: 1,
        outside: None,
        ship: None,
        heading: 0.0,
        cruise: None,
        host: None,
        connect: None,
        camera: None,
        wide: None,
        look: None,
        light: None,
        scale: None,
        detail: Detail::default(),
        biome: Biome::default(),
        seed: SEED,
        unseen: Unseen::default(),
        vision: Vision::default(),
        style: Look::default(),
        nav: false,
        senses: false,
        body: None,
        tune: Vec::new(),
        debug: false,
        unnoticed: false,
        script: None,
        screenshot: None,
        video: None,
        sounds: None,
        no_hud: false,
        state: false,
        size: [1280, 800],
    };
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--help" | "-h" => return Ok(None),
            "--state" => options.state = true,
            "--sounds" => options.sounds = Some(value()?.into()),
            "--no-hud" => options.no_hud = true,
            "--video" => options.video = Some(value()?.into()),
            "--tune" => {
                let value = value()?;
                let (path, to) = value.split_once('=').ok_or("--tune needs PATH=VALUE")?;
                options.tune.push((format!("/{path}"), number(to)?));
            }
            "--vision" => {
                options.vision = match value()?.to_ascii_lowercase().as_str() {
                    "around" => Vision::AllAround,
                    "cone" => Vision::Cone,
                    "outside" => Vision::ConeOutside,
                    other => return Err(format!("unknown vision '{other}'")),
                }
            }
            "--style" => {
                let name = value()?;
                let style = Style::named(&name).ok_or(format!("unknown style '{name}'"))?;
                options.style = Look::new(style);
            }
            "--effect" => {
                let value = value()?;
                let (name, to) = value.split_once('=').ok_or("--effect needs NAME=VALUE")?;
                options.style.set(name, to)?;
            }
            "--nav" => options.nav = true,
            "--senses" => options.senses = true,
            "--outside" => options.outside = options.outside.or(Some(0)),
            "--network" => options.outside = Some(number(&value()?)?),
            "--body" => {
                let name = value()?;
                let plan = creatures::ALL.iter().map(|plan| plan()).find(|plan| plan.name == name);
                options.body = Some(plan.ok_or(format!("there is no creature called {name}"))?);
            }
            "--detail" => {
                let name = value()?.to_ascii_lowercase();
                let found = Detail::ALL.into_iter().find(|detail| detail.name() == name);
                options.detail = found.ok_or_else(|| format!("unknown detail '{name}'"))?;
            }
            "--npc-ship" => {
                let text = value()?;
                let (at, to) = text.split_once(':').map_or((&*text, None), |(a, b)| (a, Some(b)));
                let at = Vec2::from(pair::<f32>(at, ',')?);
                let to = to.map(|to| pair::<f32>(to, ',')).transpose()?;
                options.npc_ships.push((at, to.map(Vec2::from)));
            }
            "--floorplan" => options.floorplan = Some(value()?),
            "--ship-seed" => options.ship_seed = number(&value()?)?,
            "--host" => options.host = Some(value()?),
            "--connect" => options.connect = Some(value()?),
            "--heading" => options.heading = number::<f32>(&value()?)?.to_radians(),
            "--cruise" => options.cruise = Some(number::<f32>(&value()?)? / 100.0),
            "--debug" => options.debug = true,
            "--invisible" => options.unnoticed = true,
            "--deck" => {
                let deck = value()?;
                options.deck = Some(deck_number(&deck)?);
            }
            "--enemy" => {
                let text = value()?;
                let (place, pos) = text.split_once(':').ok_or("--enemy needs WHERE:X,Y")?;
                let deck = if place == "outside" { None } else { Some(deck_number(place)?) };
                let [x, y] = pair(pos, ',')?;
                options.enemies.push((deck, vec2(x, y)));
            }
            "--pos" => {
                let [x, y] = pair(&value()?, ',')?;
                options.pos = Some(vec2(x, y));
            }
            "--ship" => {
                let [x, y] = pair(&value()?, ',')?;
                options.ship = Some(vec2(x, y));
            }
            "--look" => {
                let [x, y] = pair(&value()?, ',')?;
                options.look = Some(vec2(x, y));
            }
            "--wide" => {
                let angle = number(&value()?)?;
                if !(20.0..=70.0).contains(&angle) {
                    return Err("--wide must be from 20 to 70".into());
                }
                options.wide = Some(angle);
            }
            "--camera" => {
                let angle = number(&value()?)?;
                if !(30.0..=90.0).contains(&angle) {
                    return Err("--camera must be from 30 to 90".into());
                }
                options.camera = Some(angle);
            }
            "--seed" => options.seed = number(&value()?)?,
            "--biome" => {
                let name = value()?.to_ascii_lowercase();
                let found = Biome::ALL.into_iter().find(|biome| biome.rules().name == name);
                options.biome = found.ok_or_else(|| format!("unknown biome '{name}'"))?;
            }
            "--unseen" => {
                options.unseen = match value()?.to_ascii_lowercase().as_str() {
                    "flat" => Unseen::Flat,
                    "dimmed" => Unseen::Dimmed,
                    other => return Err(format!("unknown style '{other}'")),
                }
            }
            "--light" => {
                let light = number(&value()?)?;
                if !(0.0..=100.0).contains(&light) {
                    return Err("--light must be from 0 to 100".into());
                }
                options.light = Some(light);
            }
            "--scale" => {
                let scale = number(&value()?)?;
                if !(25.0..=100.0).contains(&scale) {
                    return Err("--scale must be from 25 to 100".into());
                }
                options.scale = Some(scale);
            }
            "--run" => options.script = Some(parse_script(&value()?)?),
            "--screenshot" => options.screenshot = Some(value()?.into()),
            "--size" => {
                options.size = pair(&value()?, 'x')?;
                if options.size.iter().any(|side| !(1..=8192).contains(side)) {
                    return Err("--size must be from 1x1 to 8192x8192".into());
                }
            }
            _ => return Err(format!("unknown option {arg}")),
        }
    }
    Ok(Some(options))
}

fn number<T: FromStr>(text: &str) -> Result<T, String> {
    text.parse().map_err(|_| format!("'{text}' is not a valid number here"))
}

fn pair<T: FromStr>(text: &str, separator: char) -> Result<[T; 2], String> {
    let (a, b) = text
        .split_once(separator)
        .ok_or(format!("'{text}' should be two numbers separated by '{separator}'"))?;
    Ok([number(a)?, number(b)?])
}

fn parse_script(script: &str) -> Result<Vec<Step>, String> {
    script.split_whitespace().map(parse_step).collect()
}

fn parse_step(step: &str) -> Result<Step, String> {
    let (name, value) = match step.split_once(':') {
        Some(("part", part)) => return Ok(Step::Part(part.replace('-', " "))),
        Some(("ship", file)) => return Ok(Step::Ship(file.into())),
        Some(("mouse", at)) => {
            if !at.contains(',') {
                return Ok(Step::Follow(at.replace('-', " ")));
            }
            let [x, y] = pair(at, ',')?;
            return Ok(Step::Mouse(vec2(x, y)));
        }
        Some((name, value)) => (name, Some(number::<f32>(value)?)),
        None => (step, None),
    };
    if value.is_some_and(|v| !v.is_finite()) {
        return Err(format!("'{step}' has an invalid value"));
    }
    let required = || value.ok_or(format!("'{name}' needs a value, like {name}:1"));
    Ok(match name {
        "click" => Step::Click(value.unwrap_or(0.0)),
        "rclick" => Step::RightClick,
        "aim" => Step::Aim(required()?),
        "slope" => Step::Slope(required()?),
        "zoom" => Step::Zoom(required()?),
        "turn" => Step::Turn(required()?),
        "turnback" => Step::TurnBack,
        "knock" => Step::Knock(required()?),
        "respawn" => Step::Respawn,
        "wreck" => Step::Wreck(required()?),
        "camera" => Step::Blind(required()?),
        "wait" => Step::Wait(required()?),
        keys => {
            let keys = keys.split('+').map(key).collect::<Result<_, _>>()?;
            Step::Keys(keys, value.unwrap_or(0.0))
        }
    })
}

fn key(name: &str) -> Result<KeyCode, String> {
    Ok(match name.to_ascii_uppercase().as_str() {
        "W" => KeyCode::KeyW,
        "A" => KeyCode::KeyA,
        "S" => KeyCode::KeyS,
        "D" => KeyCode::KeyD,
        "Q" => KeyCode::KeyQ,
        "E" => KeyCode::KeyE,
        "F" => KeyCode::KeyF,
        "R" => KeyCode::KeyR,
        "C" => KeyCode::KeyC,
        "SPACE" => KeyCode::Space,
        "CTRL" => KeyCode::ControlLeft,
        "1" => KeyCode::Digit1,
        "2" => KeyCode::Digit2,
        "3" => KeyCode::Digit3,
        "4" => KeyCode::Digit4,
        "5" => KeyCode::Digit5,
        "6" => KeyCode::Digit6,
        _ => return Err(format!("unknown step or key '{name}'")),
    })
}

fn run_headless(mut game: Game, mut settings: Settings, options: &Options) -> Result<(), String> {
    let screen = vec2(options.size[0] as f32, options.size[1] as f32);
    // Start out facing the bow, as there is no mouse.
    let mut input = Input::scripted(90_f32.to_radians());

    let plan = game.world().entities.anatomies[game.me()].clone();
    let mut film = match &options.video {
        Some(path) => Some(Film::new(path, options.size)?),
        None => None,
    };
    let follow = std::cell::RefCell::new(None::<String>);
    let mut next = Instant::now();
    let mut advance =
        |input: &mut Input, settings: &mut Settings, seconds: f32| -> Result<(), String> {
            // Everything lasts at least one tick, or presses would have no effect.
            for _ in 0..((seconds / DT).round() as u32).max(1) {
                if let Some(at) = follow.borrow().as_ref().and_then(|p| game.find(p, screen)) {
                    input.cursor = at;
                }
                let picture = game.frame(input, screen, settings, DT);
                if let Some(film) = &mut film {
                    film.add(&mut game, settings, &picture)?;
                }
                if !game.is_alone() {
                    next += Duration::from_secs_f32(DT);
                    thread::sleep(next.saturating_duration_since(Instant::now()));
                }
            }
            Ok(())
        };
    for step in options.script.iter().flatten() {
        match step {
            Step::Aim(degrees) => input.aim = Some(degrees.to_radians()),
            Step::Slope(slope) => input.slope = *slope,
            Step::Mouse(at) => {
                follow.replace(None);
                (input.aim, input.cursor) = (None, *at * screen);
            }
            Step::Follow(part) => {
                follow.replace(Some(part.clone()));
                input.aim = None;
            }
            Step::Part(name) => {
                let part = plan.part(name).ok_or(format!("there is no part called '{name}'"))?;
                settings.toggle_part = Some(part);
                advance(&mut input, &mut settings, 0.0)?;
            }
            Step::Knock(degrees) => {
                settings.knock = Some(degrees.to_radians());
                advance(&mut input, &mut settings, 0.0)?;
            }
            Step::Respawn => {
                settings.respawn = true;
                advance(&mut input, &mut settings, 0.0)?;
            }
            Step::Wreck(damage) => {
                settings.wreck = Some(*damage);
                advance(&mut input, &mut settings, 0.0)?;
            }
            Step::Blind(camera) => {
                settings.blind = Some((*camera as u8).saturating_sub(1));
                advance(&mut input, &mut settings, 0.0)?;
            }
            Step::Ship(file) => {
                let ship = floorplan(file)?.build(options.ship_seed)?;
                settings.new_ship = Some(Box::new(ship));
                advance(&mut input, &mut settings, 0.0)?;
            }
            Step::Zoom(amount) => input.turn_wheel(*amount, &settings.keybinds),
            Step::Turn(degrees) => input.turn(degrees.to_radians(), screen.y),
            Step::TurnBack => {
                input.press(Trigger::MiddleClick, &settings.keybinds);
                input.release(Trigger::MiddleClick);
            }
            Step::Wait(seconds) => advance(&mut input, &mut settings, *seconds)?,
            Step::Click(seconds) => {
                input.press(Trigger::LeftClick, &settings.keybinds);
                advance(&mut input, &mut settings, *seconds)?;
                input.release(Trigger::LeftClick);
            }
            Step::RightClick => {
                input.press(Trigger::RightClick, &settings.keybinds);
                advance(&mut input, &mut settings, 0.0)?;
                input.release(Trigger::RightClick);
            }
            Step::Keys(keys, seconds) => {
                keys.iter().for_each(|k| input.press(Trigger::Key(*k), &settings.keybinds));
                advance(&mut input, &mut settings, *seconds)?;
                keys.iter().for_each(|k| input.release(Trigger::Key(*k)));
            }
        }
    }

    if let Some(film) = film {
        film.finish()?;
    }
    if let Some(path) = &options.screenshot {
        let picture = game.frame(&mut input, screen, &mut settings, 0.0);
        let mut studio = Studio::new(options.size);
        // egui needs a few frames to lay out and finish fading in.
        for time in 0..4 {
            studio.draw(&game, &mut settings, &picture, time.into());
        }
        let pixels = read_pixels(&studio.renderer, &studio.texture);
        save_png(path, options.size, &pixels)
            .map_err(|e| format!("could not save {}: {e}", path.display()))?;
    }
    if options.state {
        let mut state = serde_json::to_value(game.world()).expect("world is serialisable");
        let entities = state["entities"].as_object_mut().expect("entities are an object");
        entities.remove("structures");
        println!("{state:#}");
    }
    Ok(())
}

/// Draws without a window.
struct Studio {
    renderer: Renderer,
    overlay: Overlay,
    texture: wgpu::Texture,
    ctx: egui::Context,
}

impl Studio {
    fn new(size: [u32; 2]) -> Self {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let (_, device, queue) = pollster::block_on(request_device(&instance, None));
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("screenshot"),
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let overlay = Overlay::new(&device, texture.format());
        let renderer = Renderer::new(device, queue, texture.format(), size);
        Self { renderer, overlay, texture, ctx: egui::Context::default() }
    }

    /// `time` is in seconds, for the HUD.
    fn draw(&mut self, game: &Game, settings: &mut Settings, picture: &Picture, time: f64) {
        let size = egui::vec2(self.texture.width() as f32, self.texture.height() as f32);
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            time: Some(time),
            ..Default::default()
        };
        let (mut ui, _) = hud::run(&self.ctx, raw_input, game, settings);
        let view = self.texture.create_view(&Default::default());
        self.renderer.render(&view, picture);
        self.overlay.render(&self.renderer, Some(&view), &mut ui);
    }
}

/// Records a video, by giving every tick to ffmpeg.
struct Film {
    studio: Studio,
    ffmpeg: Child,
    frames: u32,
    path: PathBuf,
    mixer: Mixer,
    /// Left and right in turns.
    heard: Vec<f32>,
}

impl Film {
    fn new(path: &PathBuf, size: [u32; 2]) -> Result<Self, String> {
        let [width, height] = size;
        let ffmpeg = Command::new("ffmpeg")
            .args(["-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgba"])
            .args(["-s", &format!("{width}x{height}"), "-r", &format!("{TICK_RATE}"), "-i", "-"])
            .args(["-pix_fmt", "yuv420p", "-crf", "18"])
            .arg(path)
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|e| format!("could not start ffmpeg: {e}"))?;
        Ok(Self {
            studio: Studio::new(size),
            ffmpeg,
            frames: 0,
            path: path.clone(),
            mixer: Mixer::default(),
            heard: Vec::new(),
        })
    }

    fn add(
        &mut self,
        game: &mut Game,
        settings: &mut Settings,
        picture: &Picture,
    ) -> Result<(), String> {
        self.studio.draw(game, settings, picture, f64::from(self.frames) * f64::from(DT));
        self.frames += 1;
        game.take_noises().into_iter().for_each(|noise| self.mixer.play(noise));
        for _ in 0..sounds::RATE / TICK_RATE {
            self.heard.extend(self.mixer.next(sounds::RATE as f32));
        }
        let pixels = read_pixels(&self.studio.renderer, &self.studio.texture);
        let input = self.ffmpeg.stdin.as_mut().expect("it was made with one");
        input.write_all(&pixels).map_err(|e| format!("ffmpeg stopped: {e}"))
    }

    fn finish(mut self) -> Result<(), String> {
        drop(self.ffmpeg.stdin.take());
        let status = self.ffmpeg.wait().map_err(|e| e.to_string())?;
        if !status.success() {
            return Err("ffmpeg could not make the video".into());
        }
        // The sound is only known now.
        let [wav, both] = ["sound.wav", "sound.mp4"].map(|end| self.path.with_extension(end));
        save_wav(&wav, &self.heard, 2)?;
        let status = Command::new("ffmpeg")
            .args(["-y", "-loglevel", "error", "-i"])
            .arg(&self.path)
            .arg("-i")
            .arg(&wav)
            .args(["-c:v", "copy", "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart"])
            .arg(&both)
            .status()
            .map_err(|e| e.to_string())?;
        if !status.success() {
            return Err("ffmpeg could not add the sound".into());
        }
        let done = std::fs::rename(&both, &self.path).and_then(|()| std::fs::remove_file(&wav));
        done.map_err(|e| e.to_string())
    }
}

fn save_sounds(folder: &Path) -> Result<(), String> {
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    for sound in Sound::ALL {
        let name = format!("{sound:?}.wav").to_lowercase();
        save_wav(&folder.join(name), &sound.samples(), 1)?;
    }
    Ok(())
}

fn save_wav(path: &Path, samples: &[f32], channels: u16) -> Result<(), String> {
    let size = samples.len() as u32 * 2;
    let mut file = Vec::with_capacity(44 + size as usize);
    file.extend(b"RIFF");
    file.extend((36 + size).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16_u32.to_le_bytes());
    file.extend(1_u16.to_le_bytes()); // whole numbers
    file.extend(channels.to_le_bytes());
    file.extend(sounds::RATE.to_le_bytes());
    file.extend((sounds::RATE * u32::from(channels) * 2).to_le_bytes());
    file.extend((channels * 2).to_le_bytes());
    file.extend(16_u16.to_le_bytes());
    file.extend(b"data");
    file.extend(size.to_le_bytes());
    for sample in samples {
        file.extend(((sample.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    std::fs::write(path, file).map_err(|e| format!("could not save {}: {e}", path.display()))
}

fn read_pixels(renderer: &Renderer, texture: &wgpu::Texture) -> Vec<u8> {
    let (width, height) = (texture.width(), texture.height());
    // Rows in the buffer have to be padded to a multiple of this.
    let stride = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let (device, queue) = (renderer.device(), renderer.queue());
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("screenshot"),
        size: u64::from(stride * height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: None,
            },
        },
        texture.size(),
    );
    queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |result| result.expect("map screenshot"));
    device.poll(wgpu::PollType::wait_indefinitely()).expect("wait for the GPU");

    let mapped = buffer.slice(..).get_mapped_range().expect("screenshot is mapped");
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for row in mapped.chunks(stride as usize) {
        pixels.extend_from_slice(&row[..width as usize * 4]);
    }
    pixels
}

fn save_png(path: &PathBuf, size: [u32; 2], rgba: &[u8]) -> Result<(), png::EncodingError> {
    // Blending leaves meaningless alpha behind, so drop it.
    let rgb: Vec<u8> = rgba.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path)?), size[0], size[1]);
    encoder.set_color(png::ColorType::Rgb);
    encoder.write_header()?.write_image_data(&rgb)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keybinds::Keybinds;

    #[test]
    fn scripts_parse() {
        let steps = parse_script("aim:-90 w+D:0.5  2 click wait:1").unwrap();
        assert_eq!(
            steps,
            [
                Step::Aim(-90.0),
                Step::Keys(vec![KeyCode::KeyW, KeyCode::KeyD], 0.5),
                Step::Keys(vec![KeyCode::Digit2], 0.0),
                Step::Click(0.0),
                Step::Wait(1.0),
            ]
        );
    }

    #[test]
    fn bad_scripts_are_rejected() {
        for script in ["jump", "aim", "W:fast", "W+:1", "wait:inf"] {
            assert!(parse_script(script).is_err(), "{script} should not parse");
        }
    }

    #[test]
    fn script_can_walk_downstairs() {
        let args = ["--pos", "5.1,1.5", "--run", "S+D:1.5"].map(String::from);
        let options = parse(args.into_iter()).unwrap().unwrap();
        let mut game = start(&options).unwrap();
        let no_deck = parse(["--deck", "9"].map(String::from).into_iter()).unwrap().unwrap();
        assert!(start(&no_deck).is_err());
        let mut input = Input::scripted(0.0);
        for key in [KeyCode::KeyS, KeyCode::KeyD] {
            input.press(Trigger::Key(key), &Keybinds::default());
        }
        for _ in 0..90 {
            game.frame(&mut input, vec2(1280.0, 800.0), &mut Settings::default(), DT);
        }
        assert_eq!(game.world().entities.places[game.me()].deck, 1);
    }
}
