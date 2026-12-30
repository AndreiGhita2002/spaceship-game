//! Draws maps of sectors from above, without the game. See `HELP`.

use std::{error::Error, fs::File, io::BufWriter, ops::RangeInclusive, path::PathBuf};

use glam::{Vec2, vec2};
use sim::{Biome, Cell, Passages, Rect, SectorNode, SectorPlan};

const HELP: &str = "\
Draws maps of sectors, many next to each other, and checks them.

  cargo run -p sim --example mapgen -- [options]

  --seeds 1-16      which ones, or only one like 7
  --biome NAME      maintenance_access unless told otherwise
  --stages          one row for each seed: 1 hollows, 2 links, 3 lines, 4 dead ends, 5 void
  --game            what the game has now, instead of what is being tried out
  --depth 2         how many sectors came before
  --size 360        pixels for each map
  --out FILE        target/mapgen.png unless told otherwise

Green: the entrance, with the ship. Red: exits. Yellow: hollows. Grey: links. Blue: lines.
Orange: dead ends. Light areas are solid, and dark ones are void. North is where ships face at first.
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
/// Half of how wide and long the ship is, and what it needs to turn around, in metres.
const SHIP_HALF: Vec2 = vec2(6.0, 10.0);
const SHIP_RADIUS: f32 = 11.7;
/// How many there are. The last one is what other maps show too.
const STAGES: usize = 5;

struct Options {
    seeds: RangeInclusive<u64>,
    biome: Biome,
    stages: bool,
    game: bool,
    depth: u32,
    size: usize,
    out: PathBuf,
}

fn options() -> Result<Options, Box<dyn Error>> {
    let mut options = Options {
        seeds: 1..=16,
        biome: Biome::MaintenanceAccess,
        stages: false,
        game: false,
        depth: 2,
        size: 360,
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
            "--game" => options.game = true,
            "--depth" => options.depth = value()?.parse()?,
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
    Ok(options)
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
            let mut map = image.map(place(i), options.size, node.biome.bounds());
            draw_plan(&mut map, &node.plan());
            map.number(seed);
            continue;
        }
        let passages = Passages::new(node);
        let fine = check(seed, &passages);
        problems += usize::from(!fine);
        for stage in 1..=STAGES {
            if options.stages || stage == STAGES {
                let at = if options.stages { place(i * STAGES + stage - 1) } else { place(i) };
                let mut map = image.map(at, options.size, passages.bounds);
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
    let fine = narrowest > SHIP_RADIUS;
    println!(
        "seed {seed:3}: {} exits, {} hollows, {} dead ends, {} islands, {:2.0}% void, at least {:.0} m wide{}",
        map.exits.len(),
        map.hollows.len(),
        map.dead_ends.len(),
        map.cells.islands(),
        map.cells.share(Cell::Void) * 100.0,
        narrowest * 2.0,
        if fine { "" } else { "   PROBLEM: too narrow for the ship" },
    );
    fine
}

fn draw_passages(map: &mut Map, passages: &Passages, stage: usize) {
    let void = stage == STAGES;
    map.paint(|pos| match passages.cells.at(pos) {
        Cell::Void if void => VOID,
        _ => SOLID,
    });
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
    if stage >= 3 {
        passages.lines.iter().for_each(|line| map.path(line, LINE));
    }
    if stage >= 4 {
        passages.dead_ends.iter().for_each(|line| map.path(line, DEAD_END));
    }
    map.ship(passages.entrance);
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
                let away = vec2(x as f32 + 0.5, y as f32 + 0.5) * self.scale;
                let pos = vec2(self.bounds.min.x + away.x, self.bounds.max.y - away.y);
                self.set(x as isize, y as isize, color(pos));
            }
        }
    }

    fn line(&mut self, from: Vec2, to: Vec2, color: Color) {
        let count = (from.distance(to) / self.scale * 2.0).ceil().max(1.0) as usize;
        for i in 0..=count {
            let pos = from.lerp(to, i as f32 / count as f32);
            let x = (pos.x - self.bounds.min.x) / self.scale + 0.01;
            let y = (self.bounds.max.y - pos.y) / self.scale + 0.01;
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                self.set(x as isize + dx, y as isize + dy, color);
            }
        }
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
