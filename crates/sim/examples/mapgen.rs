//! Draws maps of sectors from above, without the game. See `HELP`.

use std::{error::Error, fs::File, io::BufWriter, ops::RangeInclusive, path::PathBuf};

use glam::{Vec2, vec2};
use sim::{Biome, Cell, DoorStyle, Passages, Rect, SectorNode, SectorPlan, Slat, Streets};

const HELP: &str = "\
Draws maps of sectors, many next to each other, and checks them.

  cargo run -p sim --example mapgen -- [options]

  --seeds 1-16      which ones, or only one like 7
  --biome NAME      maintenance_access unless told otherwise
  --stages          one row for each seed: 1 hollows, 2 links, 3 lines, 4 dead ends, 5 void,
                    6 districts, 7 streets and docks, 8 sections, 9 rooms, 10 doors
  --stage 8         only this one of them
  --at 0,100        looks closer at a place, in metres from the entrance. Or at the first
                    opening, dock, room or special
  --span 80         and how much of it to show
  --game            what the game has now, instead of what is being tried out
  --depth 2         how many sectors came before. 0 unless told otherwise, like in the game
  --size 360        pixels for each map
  --out FILE        target/mapgen.png unless told otherwise

Green: the entrance, with the ship. Red: exits. Yellow: hollows. Grey: links. Blue: lines.
Orange: dead ends. White: main streets. Cyan: other streets. Pink: where they open to the void.
Purple: docks, and from close how a ship stops there, with a green dot at its bow. Brown: rooms.
Gold: special rooms, with a star. Light green: where resources could be.
Sections: a colour each, with crossings in white and a red heavy door in each.
Doors: yellow light ones, orange split ones, red heavy ones.
Light areas are solid, and dark ones are void. North is where ships face at first.
From close, streets are as wide as they are, and the yellow dots at openings are as large as people.
Maps with a red frame have a problem, which is in the list.";

type Color = [u8; 3];
const SOLID: Color = [74, 78, 88];
const VOID: Color = [14, 17, 28];
const HOLLOW: Color = [240, 205, 80];
const LINK: Color = [150, 150, 160];
const LINE: Color = [90, 180, 250];
const DEAD_END: Color = [250, 145, 50];
const ENTRANCE: Color = [90, 220, 120];
const EXIT: Color = [235, 75, 75];
const SHIP: Color = [255, 255, 255];
const GAP: usize = 10;
/// Half of how wide and long the ship is, in metres.
const SHIP_HALF: Vec2 = vec2(6.0, 10.0);
/// How many there are. The last one is what other maps show too.
const STAGES: usize = 10;
const MAIN_STREET: Color = [235, 235, 240];
const STREET: Color = [95, 185, 190];
const OPENING: Color = [255, 90, 200];
const PERSON: Color = [255, 220, 60];
const DOCK: Color = [170, 110, 255];
const ROOM: Color = [176, 128, 88];
const SPECIAL: Color = [250, 190, 40];
const RESOURCE: Color = [150, 255, 130];
const LIGHT_DOOR: Color = [255, 240, 110];
const SPLIT_DOOR: Color = [255, 130, 30];
const HEAVY_DOOR: Color = [255, 40, 60];
/// Districts at an angle are tinted, and messy ones are red.
const DISTRICTS: [Color; 3] = [[74, 78, 88], [70, 92, 120], [120, 76, 72]];

struct Options {
    seeds: RangeInclusive<u64>,
    biome: Biome,
    stages: bool,
    stage: usize,
    game: bool,
    depth: u32,
    size: usize,
    at: Option<At>,
    span: f32,
    out: PathBuf,
}

#[derive(Clone, Copy)]
enum At {
    Place(Vec2),
    /// The first of these, wherever that is.
    Opening,
    Dock,
    Room,
    Special,
}

fn options() -> Result<Options, Box<dyn Error>> {
    let mut options = Options {
        seeds: 1..=16,
        biome: Biome::MaintenanceAccess,
        stages: false,
        stage: STAGES,
        game: false,
        depth: 0,
        size: 360,
        at: None,
        span: 80.0,
        out: "target/mapgen.png".into(),
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--seeds" => {
                let value = value()?;
                let (first, last) = value.split_once('-').unwrap_or((&value, &value));
                options.seeds = first.parse()?..=last.parse()?;
            }
            "--biome" => {
                let name = value()?;
                let found = Biome::ALL.into_iter().find(|biome| biome.rules().name == name);
                options.biome = found.ok_or(format!("unknown biome '{name}'"))?;
            }
            "--stages" => options.stages = true,
            "--stage" => options.stage = value()?.parse()?,
            "--game" => options.game = true,
            "--depth" => options.depth = value()?.parse()?,
            "--at" => {
                let value = value()?;
                options.at = Some(match value.split_once(',') {
                    Some((x, y)) => At::Place(vec2(x.parse()?, y.parse()?)),
                    None => match value.as_str() {
                        "opening" => At::Opening,
                        "dock" => At::Dock,
                        "room" => At::Room,
                        "special" => At::Special,
                        _ => return Err("--at needs a place like 0,100. See --help".into()),
                    },
                });
            }
            "--span" => options.span = value()?.parse()?,
            "--size" => options.size = value()?.parse()?,
            "--out" => options.out = value()?.into(),
            "--help" | "-h" => {
                println!("{HELP}");
                std::process::exit(0);
            }
            other => return Err(format!("unknown option '{other}'. Try --help").into()),
        }
    }
    let count = options.seeds.end().checked_sub(*options.seeds.start()).map_or(0, |last| last + 1);
    if !(1..=100).contains(&count) || !(50..=2000).contains(&options.size) {
        return Err("between 1 and 100 seeds, with 50 to 2000 pixels each".into());
    }
    if !(1.0..=2000.0).contains(&options.span) {
        return Err("--span is between 1 and 2000 metres".into());
    }
    Ok(options)
}

impl Options {
    fn view(&self, all: Rect, map: Option<&Passages>) -> Rect {
        let first = |find: fn(&Passages) -> Option<Vec2>| map.and_then(find).unwrap_or_default();
        let middle = match self.at {
            None => return all,
            Some(At::Place(pos)) => pos,
            Some(At::Opening) => first(|map| map.streets.openings.first().copied()),
            Some(At::Dock) => first(|map| map.streets.docks.first().map(|dock| dock.opening)),
            Some(At::Room) => first(|map| {
                map.rooms.iter().find(|room| !room.special).map(|room| room.shape.middle)
            }),
            Some(At::Special) => first(|map| {
                map.rooms.iter().find(|room| room.special).map(|room| room.shape.middle)
            }),
        };
        Rect { min: middle, max: middle }.grow(self.span * 0.5)
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let options = options()?;
    let new = options.biome == Biome::MaintenanceAccess && !options.game;
    if options.stages && !new {
        return Err("only what is being tried out for maintenance_access has stages".into());
    }
    let count = options.seeds.clone().count();
    let columns = if options.stages { STAGES } else { (count as f32).sqrt().ceil() as usize };
    let rows = if options.stages { count } else { count.div_ceil(columns) };
    let side = options.size + GAP;
    let mut image = Image::new([columns * side + GAP, rows * side + GAP]);

    let mut problems = 0;
    for (i, seed) in options.seeds.clone().enumerate() {
        let node = SectorNode { seed, biome: options.biome, depth: options.depth };
        let place = |i: usize| [GAP + i % columns * side, GAP + i / columns * side];
        if !new {
            let view = options.view(node.biome.bounds(), None);
            let mut map = image.map(place(i), options.size, view);
            draw_plan(&mut map, &node.plan());
            map.number(seed);
            continue;
        }
        let passages = Passages::new(node);
        let fine = check(seed, &passages);
        problems += usize::from(!fine);
        for stage in 1..=STAGES {
            if options.stages || stage == options.stage {
                let at = if options.stages { place(i * STAGES + stage - 1) } else { place(i) };
                let view = options.view(passages.bounds, Some(&passages));
                let mut map = image.map(at, options.size, view);
                draw_passages(&mut map, &passages, stage);
                map.number(seed);
                if !fine {
                    map.frame();
                }
            }
        }
    }
    image.save(&options.out)?;
    if new {
        println!("{problems} of {count} have a problem");
    }
    println!("saved {}", options.out.display());
    Ok(())
}

/// Lists what a map is like. Returns false if ships can't get everywhere.
fn check(seed: u64, map: &Passages) -> bool {
    let exits = map.exits.iter().map(Rect::center);
    let ends = map.dead_ends.iter().filter_map(|line| line.last()).copied();
    let goals: Vec<Vec2> = exits.chain(ends).collect();
    let ways = map.cells.widest_ways(map.entrance, &goals);
    let narrowest = ways.iter().copied().fold(f32::INFINITY, f32::min);
    let ways = map.cells.ways_for_ship(map.entrance, SHIP_HALF + 0.5, &goals);
    let fine = ways.iter().all(|way| *way);
    let doors = |style| map.doors.iter().flatten().filter(|door| door.style == style).count();
    println!(
        "seed {seed:3}: {} exits, {} hollows, {} dead ends, {} islands, {:2.0}% void, at least {:.0} m wide, \
         {:4.1} km of streets, {} openings, {} docks, {} sections with {} crossings, {} rooms ({} special), {} resources, doors: {} light, {} split, {} heavy, at most {} in one network{}",
        map.exits.len(),
        map.hollows.len(),
        map.dead_ends.len(),
        map.cells.islands(),
        map.cells.share(Cell::Void) * 100.0,
        narrowest * 2.0,
        map.streets.length() / 1000.0,
        map.streets.openings.len(),
        map.streets.docks.len(),
        map.streets.sections.iter().collect::<std::collections::BTreeSet<_>>().len(),
        map.streets.crossings.len(),
        map.rooms.len(),
        map.rooms.iter().filter(|room| room.special).count(),
        map.rooms.iter().map(|room| room.resources.len()).sum::<usize>(),
        doors(DoorStyle::Light),
        doors(DoorStyle::Split),
        doors(DoorStyle::Heavy),
        map.doors.iter().map(Vec::len).max().unwrap_or(0),
        if fine { "" } else { "   PROBLEM: ships don't get everywhere" },
    );
    fine
}

fn draw_passages(map: &mut Map, passages: &Passages, stage: usize) {
    map.paint(|pos| match passages.cells.at(pos) {
        Cell::Void if stage >= 5 => VOID,
        _ if stage == 6 => passages.streets.district(pos).map_or(SOLID, |district| {
            let turned = district.along.abs().min_element() > 0.01;
            if district.messy { DISTRICTS[2] } else { DISTRICTS[usize::from(turned)] }
        }),
        _ => SOLID,
    });
    if stage >= 7 {
        for dock in &passages.streets.docks {
            map.slat(&dock.platform, DOCK);
        }
        // The wide ones last, so that they aren't hidden.
        let mut streets: Vec<_> = passages.streets.streets.iter().collect();
        streets.sort_by(|a, b| a.width.total_cmp(&b.width));
        let widest = streets.last().map_or(0.0, |street| street.width);
        for street in streets {
            let color = if street.width == widest { MAIN_STREET } else { STREET };
            map.street(street.ends, street.width, color);
        }
        if stage == 8 {
            let Streets { streets, sections, crossings, .. } = &passages.streets;
            for (street, section) in streets.iter().zip(sections) {
                map.street(street.ends, street.width, section_color(*section));
            }
            for (i, door) in crossings {
                map.street(streets[*i].ends, streets[*i].width, MAIN_STREET);
                map.dot(door.shape.middle, 2.2 * map.scale, HEAVY_DOOR);
            }
        }
        for opening in &passages.streets.openings {
            map.dot(*opening, 2.5 * map.scale, OPENING);
            if map.scale < 0.4 {
                map.dot(*opening, sim::AGENT_RADIUS, PERSON);
            }
        }
        for dock in &passages.streets.docks {
            if map.scale < 0.4 {
                let half = vec2(SHIP_HALF.y, SHIP_HALF.x);
                let hull = Slat { middle: dock.ship, along: dock.bow, half };
                map.outline(&hull.corners(), SHIP);
                map.dot(dock.ship + dock.bow * 8.0, 0.8, ENTRANCE);
            }
        }
    }
    if stage >= 9 {
        for room in &passages.rooms {
            map.slat(&room.shape, if room.special { SPECIAL } else { ROOM });
            map.street(room.door.ends, room.door.width, STREET);
            for pos in &room.resources {
                map.dot(*pos, (0.6 * map.scale).max(0.35), RESOURCE);
            }
        }
        for room in passages.rooms.iter().filter(|room| room.special) {
            map.star(room.shape.middle);
        }
    }
    if stage >= 10 {
        for door in passages.doors.iter().flatten() {
            let color = match door.style {
                DoorStyle::Light => LIGHT_DOOR,
                DoorStyle::Split => SPLIT_DOOR,
                DoorStyle::Heavy => HEAVY_DOOR,
            };
            map.dot(door.shape.middle, 2.2 * map.scale, color);
            map.slat(&door.shape, color);
        }
    }
    for exit in &passages.exits {
        map.outline(&exit.corners(), EXIT);
    }
    for hollow in &passages.hollows {
        let cut = hollow.half.element_sum() * 0.75;
        let [x, y] = hollow.half.to_array();
        let quarter = [vec2(x, cut - x), vec2(cut - y, y)];
        let [a, b] = quarter;
        let flip = |v: Vec2, x: f32, y: f32| hollow.middle + v * vec2(x, y);
        let corners = [
            flip(a, 1.0, 1.0),
            flip(b, 1.0, 1.0),
            flip(b, -1.0, 1.0),
            flip(a, -1.0, 1.0),
            flip(a, -1.0, -1.0),
            flip(b, -1.0, -1.0),
            flip(b, 1.0, -1.0),
            flip(a, 1.0, -1.0),
        ];
        map.outline(&corners, HOLLOW);
    }
    if stage == 2 {
        passages.links.iter().for_each(|link| map.line(link.ends[0], link.ends[1], LINK));
    }
    if (3..8).contains(&stage) {
        passages.lines.iter().for_each(|line| map.path(line, LINE));
    }
    if (4..8).contains(&stage) {
        passages.dead_ends.iter().for_each(|line| map.path(line, DEAD_END));
    }
    map.ship(passages.entrance);
}

/// Different enough for those close to each other.
fn section_color(section: usize) -> Color {
    let turn = section as f32 * 0.618_034 * std::f32::consts::TAU;
    [0.0, 2.1, 4.2].map(|part| (165.0 + 85.0 * (turn + part).cos()) as u8)
}

fn draw_plan(map: &mut Map, plan: &SectorPlan) {
    map.paint(|pos| {
        let solid = plan.obstacles.iter().any(|obstacle| obstacle.shape.distance(pos) <= 0.0);
        if solid { SOLID } else { VOID }
    });
    for exit in &plan.exits {
        map.outline(&exit.area.corners(), EXIT);
    }
    map.ship(Vec2::ZERO);
}

struct Image {
    size: [usize; 2],
    pixels: Vec<Color>,
}

impl Image {
    fn new(size: [usize; 2]) -> Self {
        Self { size, pixels: vec![[32, 33, 38]; size[0] * size[1]] }
    }

    fn map(&mut self, corner: [usize; 2], size: usize, bounds: Rect) -> Map<'_> {
        let scale = bounds.size().max_element() / size as f32;
        Map { image: self, corner, size, bounds, scale }
    }

    fn save(&self, path: &PathBuf) -> Result<(), Box<dyn Error>> {
        let [width, height] = self.size.map(|size| size as u32);
        let mut encoder = png::Encoder::new(BufWriter::new(File::create(path)?), width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.write_header()?.write_image_data(self.pixels.as_flattened())?;
        Ok(())
    }
}

/// One of the maps in an image. Places on it are in metres, with +Y up.
struct Map<'a> {
    image: &'a mut Image,
    corner: [usize; 2],
    size: usize,
    bounds: Rect,
    /// Metres for each pixel.
    scale: f32,
}

impl Map<'_> {
    fn set(&mut self, x: isize, y: isize, color: Color) {
        let size = self.size as isize;
        if (0..size).contains(&x) && (0..size).contains(&y) {
            let [left, top] = self.corner;
            let i = (top + y as usize) * self.image.size[0] + left + x as usize;
            self.image.pixels[i] = color;
        }
    }

    fn paint(&mut self, color: impl Fn(Vec2) -> Color) {
        for y in 0..self.size {
            for x in 0..self.size {
                self.set(x as isize, y as isize, color(self.pos(x, y)));
            }
        }
    }

    fn line(&mut self, from: Vec2, to: Vec2, color: Color) {
        let pixel = self.scale;
        self.thin_line(from, to, color);
        self.thin_line(from + vec2(pixel, 0.0), to + vec2(pixel, 0.0), color);
        self.thin_line(from - vec2(0.0, pixel), to - vec2(0.0, pixel), color);
        self.thin_line(from + vec2(pixel, -pixel), to + vec2(pixel, -pixel), color);
    }

    fn thin_line(&mut self, from: Vec2, to: Vec2, color: Color) {
        let count = (from.distance(to) / self.scale).ceil().max(1.0) as usize;
        for i in 0..=count {
            let pos = from.lerp(to, i as f32 / count as f32);
            let x = ((pos.x - self.bounds.min.x) / self.scale + 0.01).floor();
            let y = ((self.bounds.max.y - pos.y) / self.scale + 0.01).floor();
            self.set(x as isize, y as isize, color);
        }
    }

    /// As wide as it is, but never so thin that nobody sees it.
    fn street(&mut self, ends: [Vec2; 2], width: f32, color: Color) {
        if width < self.scale * 2.0 {
            return self.thin_line(ends[0], ends[1], color);
        }
        // Round ends close the gaps at corners.
        let (dir, length) = (ends[1] - ends[0]).normalize_and_length();
        self.fill(Rect::new(ends[0], ends[1]).grow(width * 0.5), color, |pos| {
            let along = (pos - ends[0]).dot(dir).clamp(0.0, length);
            pos.distance(ends[0] + dir * along) < width * 0.5
        });
    }

    fn slat(&mut self, shape: &Slat, color: Color) {
        let corners = shape.corners();
        let (min, max) = corners.iter().fold((corners[0], corners[0]), |(min, max), corner| {
            (min.min(*corner), max.max(*corner))
        });
        self.fill(Rect { min, max }.grow(self.scale), color, |pos| shape.contains(pos));
    }

    /// As large at any scale.
    fn star(&mut self, middle: Vec2) {
        for i in 0..4 {
            let ray = Vec2::from_angle(i as f32 * std::f32::consts::FRAC_PI_4) * 6.0 * self.scale;
            self.line(middle - ray, middle + ray, [255, 255, 255]);
        }
    }

    fn dot(&mut self, middle: Vec2, radius: f32, color: Color) {
        let area = Rect { min: middle, max: middle }.grow(radius);
        self.fill(area, color, |pos| pos.distance(middle) < radius);
    }

    fn fill(&mut self, area: Rect, color: Color, inside: impl Fn(Vec2) -> bool) {
        let limit = |v: f32| v.clamp(0.0, self.size as f32);
        let from = (area.min.x - self.bounds.min.x, self.bounds.max.y - area.max.y);
        let to = (area.max.x - self.bounds.min.x, self.bounds.max.y - area.min.y);
        let xs = limit(from.0 / self.scale) as usize..limit((to.0 / self.scale).ceil()) as usize;
        let ys = limit(from.1 / self.scale) as usize..limit((to.1 / self.scale).ceil()) as usize;
        for y in ys {
            for x in xs.clone() {
                if inside(self.pos(x, y)) {
                    self.set(x as isize, y as isize, color);
                }
            }
        }
    }

    fn pos(&self, x: usize, y: usize) -> Vec2 {
        let away = vec2(x as f32 + 0.5, y as f32 + 0.5) * self.scale;
        vec2(self.bounds.min.x + away.x, self.bounds.max.y - away.y)
    }

    fn path(&mut self, points: &[Vec2], color: Color) {
        points.windows(2).for_each(|ends| self.line(ends[0], ends[1], color));
    }

    fn outline(&mut self, points: &[Vec2], color: Color) {
        self.path(points, color);
        self.line(points[points.len() - 1], points[0], color);
    }

    /// As large as it is, so that one can see where it fits.
    fn ship(&mut self, pos: Vec2) {
        let hull = Rect { min: pos - SHIP_HALF, max: pos + SHIP_HALF };
        let mut x = hull.min.x;
        while x <= hull.max.x {
            self.line(vec2(x, hull.min.y), vec2(x, hull.max.y), SHIP);
            x += self.scale;
        }
        let around = hull.grow(8.0);
        self.outline(&around.corners(), ENTRANCE);
    }

    fn frame(&mut self) {
        let size = self.size as isize;
        for i in 0..size {
            for edge in 0..4 {
                for (x, y) in [(i, edge), (i, size - 1 - edge), (edge, i), (size - 1 - edge, i)] {
                    self.set(x, y, [255, 40, 40]);
                }
            }
        }
    }

    /// In the corner.
    fn number(&mut self, number: u64) {
        const DIGITS: [[u8; 5]; 10] = [
            [7, 5, 5, 5, 7],
            [2, 6, 2, 2, 7],
            [7, 1, 7, 4, 7],
            [7, 1, 7, 1, 7],
            [5, 5, 7, 1, 1],
            [7, 4, 7, 1, 7],
            [7, 4, 7, 5, 7],
            [7, 1, 1, 1, 1],
            [7, 5, 7, 5, 7],
            [7, 5, 7, 1, 7],
        ];
        const PIXEL: isize = 3;
        for (i, digit) in number.to_string().bytes().enumerate() {
            for (row, bits) in DIGITS[usize::from(digit - b'0')].into_iter().enumerate() {
                for column in (0..3).filter(|column| bits >> (2 - column) & 1 == 1) {
                    let x = 8 + (i as isize * 4 + column) * PIXEL;
                    let y = 8 + row as isize * PIXEL;
                    for at in 0..PIXEL * PIXEL {
                        self.set(x + at % PIXEL, y + at / PIXEL, [255, 255, 255]);
                    }
                }
            }
        }
    }
}
